//! 调试台界面：请求页签、参数表、Body 编辑、响应查看和发送历史。
//! 宿主没有官方 Swing 那样的嵌套分栏，这里用工具栏页签和明细面板还原操作顺序。

use openidea_plugin::views::{Body, Button, Field, FieldValue, ListItem, Table, View};
use openidea_plugin::{Error, host};

use crate::debug::{BodyMode, Draft, HistoryEntry, RawKind, Row, RowKind};
use crate::scan::{Api, ParamKind};

pub const VIEW: &str = "debug";
const HOST: &str = "host";
const BODY: &str = "body";
const RESPONSE_TEXT_LIMIT: usize = 512 * 1024;

/// 请求区的六个页签，顺序与官方一致。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RequestPage {
    Headers,
    #[default]
    Query,
    Path,
    Body,
    Cookies,
    Response,
}

impl RequestPage {
    pub fn from_button(id: &str) -> Option<Self> {
        match id {
            "page:headers" => Some(Self::Headers),
            "page:query" => Some(Self::Query),
            "page:path" => Some(Self::Path),
            "page:body" => Some(Self::Body),
            "page:cookies" => Some(Self::Cookies),
            "page:response" => Some(Self::Response),
            _ => None,
        }
    }

    /// 选中接口时优先落到有内容的页签，减少一次手动切换。
    pub fn initial(api: &Api) -> Self {
        if api.params.iter().any(|param| {
            matches!(param.kind, ParamKind::Body | ParamKind::Form | ParamKind::Part)
        }) {
            Self::Body
        } else if api.path.contains('{') || api.params.iter().any(|param| param.kind == ParamKind::Path) {
            Self::Path
        } else if api.params.iter().any(|param| param.kind == ParamKind::Query) {
            Self::Query
        } else if api.params.iter().any(|param| param.kind == ParamKind::Header) {
            Self::Headers
        } else if api.params.iter().any(|param| param.kind == ParamKind::Cookie) {
            Self::Cookies
        } else {
            Self::Query
        }
    }
}

/// 响应区的子页签，对应官方 Response 内的 Pretty / Raw / Preview 和 Header / Cookie。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResponseTab {
    #[default]
    Pretty,
    Raw,
    Preview,
    Headers,
    Cookies,
}

impl ResponseTab {
    pub fn from_button(id: &str) -> Option<Self> {
        match id {
            "resp:pretty" => Some(Self::Pretty),
            "resp:raw" => Some(Self::Raw),
            "resp:preview" => Some(Self::Preview),
            "resp:headers" => Some(Self::Headers),
            "resp:cookies" => Some(Self::Cookies),
            _ => None,
        }
    }
}

fn table_kind(page: RequestPage, draft: &Draft) -> Option<RowKind> {
    match page {
        RequestPage::Headers => Some(RowKind::Header),
        RequestPage::Query => Some(RowKind::Query),
        RequestPage::Path => Some(RowKind::Path),
        RequestPage::Cookies => Some(RowKind::Cookie),
        RequestPage::Body => match draft.body_mode {
            BodyMode::FormData => Some(RowKind::FormData),
            BodyMode::Urlencoded => Some(RowKind::Urlencoded),
            BodyMode::None | BodyMode::Raw => None,
        },
        RequestPage::Response => None,
    }
}

/// 根据当前页签生成请求区内容。
pub fn request_page(api: &Api, draft: &Draft, page: RequestPage) -> Body {
    if page == RequestPage::Body {
        match draft.body_mode {
            BodyMode::FormData | BodyMode::Urlencoded => {
                let kind = if draft.body_mode == BodyMode::FormData { RowKind::FormData } else { RowKind::Urlencoded };
                return rows_table(draft.rows(kind));
            }
            BodyMode::None => {
                return Body::Form(vec![
                    Field::new(HOST, "Host", FieldValue::Text(draft.host.clone())),
                    Field::new("endpoint", "接口", FieldValue::readonly_text(&format!("{} {}", api.method, api.path), false)),
                    Field::new("body-mode", "Body 模式", FieldValue::readonly_text("none（不发送请求体）", false)),
                ]);
            }
            BodyMode::Raw => {
                let raw_name = match draft.raw_kind {
                    RawKind::Json => "JSON",
                    RawKind::Xml => "XML",
                    RawKind::Html => "HTML",
                    RawKind::Text => "Text",
                };
                return Body::Form(vec![
                    Field::new(HOST, "Host", FieldValue::Text(draft.host.clone())),
                    Field::new("endpoint", "接口", FieldValue::readonly_text(&format!("{} {}", api.method, api.path), false)),
                    Field::new("body-mode", "Body 模式", FieldValue::readonly_text(&format!("raw / {raw_name}"), false)),
                    Field::new(BODY, "请求体", FieldValue::Multiline(draft.body.clone())),
                ]);
            }
        }
    }
    if page == RequestPage::Response {
        return Body::Message("发送请求后在这里查看响应。".into());
    }
    match table_kind(page, draft) {
        Some(kind) => rows_table(draft.rows(kind)),
        None => Body::Message("当前页签没有参数。".into()),
    }
}

fn rows_table(rows: &[Row]) -> Body {
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            vec![
                row.key.clone(),
                row.value.clone(),
                row.ty.clone(),
                if row.required { "true" } else { "false" }.into(),
                row.description.clone(),
            ]
        })
        .collect();
    Body::Table(Table {
        columns: ["参数名", "值", "类型", "必填", "描述"].map(str::to_string).to_vec(),
        total_rows: rows.len() as u32,
        first_row: 0,
        rows,
        editable: true,
    })
}

/// 表格编辑写回草稿；最后一行的名称或值填了就自动补一个空白行。
pub fn apply_cell(page: RequestPage, row: u32, column: u32, value: &str, draft: &mut Draft) -> bool {
    let Some(kind) = table_kind(page, draft) else { return false };
    let index = row as usize;
    let is_last = index + 1 == draft.rows(kind).len();
    let Some(item) = draft.rows_mut(kind).get_mut(index) else { return false };
    match column {
        0 => item.key = value.to_string(),
        1 => item.value = value.to_string(),
        2 => {
            item.ty = value.to_string();
            item.file = value.eq_ignore_ascii_case("file");
        }
        3 => item.required = matches!(value.trim().to_ascii_lowercase().as_str(), "true" | "1" | "是"),
        4 => item.description = value.to_string(),
        _ => return false,
    }
    if is_last && !(item.key.is_empty() && item.value.is_empty()) {
        draft.rows_mut(kind).push(Row { ty: "string".into(), ..Row::default() });
    }
    true
}

pub fn insert_row(page: RequestPage, before: u32, draft: &mut Draft) -> bool {
    let Some(kind) = table_kind(page, draft) else { return false };
    let rows = draft.rows_mut(kind);
    let index = (before as usize).min(rows.len());
    rows.insert(index, Row { ty: "string".into(), ..Row::default() });
    true
}

pub fn delete_rows(page: RequestPage, rows: &[u32], draft: &mut Draft) -> bool {
    let Some(kind) = table_kind(page, draft) else { return false };
    let list = draft.rows_mut(kind);
    let mut indexes: Vec<usize> = rows.iter().map(|row| *row as usize).collect();
    indexes.sort_unstable();
    indexes.dedup();
    for index in indexes.into_iter().rev() {
        if index < list.len() {
            list.remove(index);
        }
    }
    if list.is_empty() {
        list.push(Row { ty: "string".into(), ..Row::default() });
    }
    true
}

/// 当前选中的表单行是否允许选择文件；树节点选中事件由主模块传入行号。
pub fn selected_file_row(page: RequestPage, row: u32, draft: &Draft) -> Option<usize> {
    if page != RequestPage::Body || draft.body_mode != BodyMode::FormData {
        return None;
    }
    let index = row as usize;
    draft.form.get(index).filter(|item| item.file).map(|_| index)
}

pub fn set_file(page: RequestPage, row: u32, path: &str, draft: &mut Draft) -> bool {
    let Some(index) = selected_file_row(page, row, draft) else { return false };
    if let Some(item) = draft.form.get_mut(index) {
        item.value = path.to_string();
        return true;
    }
    false
}

/// 搜索关键字按接口名、路径、注释匹配，和官方 `Ctrl+\` 的行为一致。
pub fn filter<'a>(apis: &'a [Api], query: &str) -> Vec<&'a Api> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return apis.iter().collect();
    }
    apis.iter()
        .filter(|api| {
            api.name.to_ascii_lowercase().contains(&q)
                || api.path.to_ascii_lowercase().contains(&q)
                || api.summary.to_ascii_lowercase().contains(&q)
                || api.class_name.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// 未选中接口时展示可搜索的接口列表。
pub fn render(apis: &[Api], query: &str, hint: &str) -> View {
    let list: Vec<ListItem> = filter(apis, query)
        .into_iter()
        .map(|api| {
            let label = if api.summary.is_empty() { api.name.clone() } else { api.summary.clone() };
            ListItem::new(
                &if api.file.is_empty() {
                    crate::view::manual_endpoint_key(api)
                } else {
                    crate::view::endpoint_key(api)
                },
                &label,
            )
            .icon("method")
            .detail(&format!("{} {}", api.method, api.path))
        })
        .collect();
    if list.is_empty() {
        return View::message("没有匹配的接口，换个关键字试试。")
            .button(Button::new("refresh", "刷新").icon("refresh"))
            .button(Button::new("search", "搜索").icon("search"))
            .status(hint);
    }
    View::new(Body::List(list))
        .button(Button::new("refresh", "刷新").icon("refresh"))
        .button(Button::new("search", "搜索").icon("search"))
        .status(&format!("{hint} · 双击接口打开调试表单"))
}

/// 表单事件写回草稿；返回是否发生了变更。
pub fn apply_event(event: &openidea_plugin::views::ViewEvent, draft: &mut Draft) -> bool {
    let openidea_plugin::views::ViewEvent::Field(key, value) = event else { return false };
    if key == HOST {
        draft.host = value.clone();
        return true;
    }
    if key == BODY {
        draft.body = value.clone();
        return true;
    }
    false
}

/// 复制响应体，方便贴到别处对比。
pub fn copy_body(text: &str) -> Result<(), Error> {
    host::copy_to_clipboard(text)
}

/// 把响应保存到用户选择的文件；扩展名按内容类型猜，省得每次手输。
pub fn save_body(ex: &crate::debug::Exchange, project: &openidea_plugin::Project) -> Result<bool, Error> {
    let image_type = image_type(ex);
    let name = if let Some((_, extension)) = image_type {
        format!("response.{extension}")
    } else if ex.body.trim_start().starts_with('{') || ex.body.trim_start().starts_with('[') {
        "response.json".to_string()
    } else {
        "response.txt".to_string()
    };
    let dialog = openidea_plugin::FileDialog {
        save: true,
        name: Some(name),
        filters: vec![
            openidea_plugin::FileFilter { name: "JSON".into(), extensions: vec!["json".into()] },
            openidea_plugin::FileFilter { name: "文本".into(), extensions: vec!["txt".into()] },
            openidea_plugin::FileFilter { name: "图片".into(), extensions: vec!["png".into(), "jpg".into(), "gif".into(), "webp".into()] },
        ],
    };
    let Some(path) = host::pick_file("保存响应", &dialog)? else { return Ok(false) };
    // 只允许保存到项目内，避免暗中要求任意目录的高风险写权限。
    let root = project.root()?;
    if !path.starts_with(&format!("{}/", root.trim_end_matches('/'))) {
        return Err(Error::Invalid("请选择当前项目内的保存位置".into()));
    }
    if image_type.is_some() {
        return Err(Error::Invalid("当前宿主仅允许项目内文本写入；图片可预览，暂不能保存原始字节".into()));
    }
    project.write_file(&path, &ex.body)?;
    Ok(true)
}

/// 响应正文区：Pretty / Raw / Preview / Header / Cookie。
pub fn response_page(ex: &crate::debug::Exchange, tab: ResponseTab) -> Body {
    match tab {
        ResponseTab::Pretty => Body::Form(vec![Field::new(
            "response-pretty",
            "响应正文",
            FieldValue::readonly_text(&clip(&ex.pretty_body()), true),
        )]),
        ResponseTab::Raw => Body::Form(vec![Field::new(
            "response-raw",
            "原始响应",
            FieldValue::readonly_text(&clip(&ex.body), true),
        )]),
        ResponseTab::Preview => Body::Html(preview_html(ex)),
        ResponseTab::Headers => {
            let rows: Vec<Vec<String>> =
                ex.headers.iter().map(|(key, value)| vec![key.clone(), value.clone()]).collect();
            Body::Table(Table {
                columns: ["Header", "值"].map(str::to_string).to_vec(),
                total_rows: rows.len() as u32,
                first_row: 0,
                rows,
                editable: false,
            })
        }
        ResponseTab::Cookies => {
            let rows: Vec<Vec<String>> = ex
                .headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, value)| cookie_row(value))
                .collect();
            Body::Table(Table {
                columns: ["名称", "值", "域名", "路径", "过期时间", "HttpOnly", "Secure"]
                    .map(str::to_string)
                    .to_vec(),
                total_rows: rows.len() as u32,
                first_row: 0,
                rows,
                editable: false,
            })
        }
    }
}

fn clip(text: &str) -> String {
    if text.len() <= RESPONSE_TEXT_LIMIT {
        return text.to_string();
    }
    let mut end = RESPONSE_TEXT_LIMIT;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…（响应过大，已截断）", &text[..end])
}

fn cookie_row(value: &str) -> Vec<String> {
    let mut parts = value.split(';');
    let first = parts.next().unwrap_or("").trim();
    let (name, value) = first.split_once('=').unwrap_or((first, ""));
    let mut row = vec![name.trim().to_string(), value.trim().to_string(), String::new(), String::new(), String::new(), String::new(), String::new()];
    for attr in parts {
        let (key, value) = attr.trim().split_once('=').unwrap_or((attr.trim(), ""));
        match key.to_ascii_lowercase().as_str() {
            "domain" => row[2] = value.to_string(),
            "path" => row[3] = value.to_string(),
            "expires" => row[4] = value.to_string(),
            "httponly" => row[5] = "true".into(),
            "secure" => row[6] = "true".into(),
            _ => {}
        }
    }
    row
}

fn preview_html(ex: &crate::debug::Exchange) -> String {
    let content_type = ex
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.to_ascii_lowercase())
        .unwrap_or_default();
    if let Some((mime, _)) = image_type(ex) {
        // 沙箱仅允许 data: 图片，不能让响应中的 URL 触发额外网络请求。
        if ex.bytes.len() > 2 * 1024 * 1024 {
            "<html><body>图片超过 2 MiB，请使用保存响应查看。</body></html>".to_string()
        } else {
            format!("<html><body style=\"margin:0;display:grid;place-items:center;background:var(--openidea-bg)\"><img style=\"max-width:100%;max-height:100vh;object-fit:contain\" src=\"data:{mime};base64,{}\"></body></html>", base64(&ex.bytes))
        }
    } else if content_type.contains("html") {
        ex.body.clone()
    } else {
        let escaped = escape_html(&ex.pretty_body());
        // 官方有“自动换行”开关，这里按设置决定正文是否按宽度折行。
        let wrap = match host::setting_string("responseWrap").as_deref().map(str::trim) {
            Some("0") | Some("false") => "pre",
            _ => "pre-wrap",
        };
        format!(
            r#"<html><body style="margin:0;padding:12px;background:var(--openidea-bg);color:var(--openidea-fg)"><pre style="white-space:{wrap};font-family:var(--openidea-font-mono,monospace);font-size:12px">{escaped}</pre></body></html>"#
        )
    }
}

fn image_type(ex: &crate::debug::Exchange) -> Option<(&'static str, &'static str)> {
    let value = ex.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case("content-type"))?.1.to_ascii_lowercase();
    match value.split(';').next()?.trim() {
        "image/png" => Some(("image/png", "png")),
        "image/jpeg" => Some(("image/jpeg", "jpg")),
        "image/gif" => Some(("image/gif", "gif")),
        "image/webp" => Some(("image/webp", "webp")),
        _ => None,
    }
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as usize;
        let second = chunk.get(1).copied().unwrap_or(0) as usize;
        let third = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[first >> 2] as char);
        out.push(TABLE[((first & 3) << 4) | (second >> 4)] as char);
        out.push(if chunk.len() > 1 { TABLE[((second & 15) << 2) | (third >> 6)] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[third & 63] as char } else { '=' });
    }
    out
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 响应详情：状态、头、体，供接口树下方明细面板复用。
pub fn response_text(ex: &crate::debug::Exchange) -> String {
    let mut out = format!("HTTP {} · {}\n\n", ex.status, ex.url);
    for (key, value) in &ex.headers {
        out.push_str(&format!("{key}: {value}\n"));
    }
    out.push('\n');
    out.push_str(&clip(&ex.pretty_body()));
    out
}

/// 发送历史列表：每个接口单独保留 20 条。
pub fn history_list(entries: &[HistoryEntry]) -> View {
    if entries.is_empty() {
        return View::message("这个接口还没有发送历史。发送一次请求后会自动记录。")
            .button(Button::new("back", "返回表单").icon("back"));
    }
    let items: Vec<ListItem> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            ListItem::new(&format!("hist:{index}"), &entry.summary())
                .icon("history")
                .detail(&format!("请求 {} B · 响应 {} B", entry.request.len(), entry.response.len()))
        })
        .collect();
    View::new(Body::List(items))
        .button(Button::new("back", "返回表单").icon("back"))
        .status(&format!("最近 {} 条发送记录", entries.len()))
}

pub fn history_detail(entry: &HistoryEntry) -> Body {
    Body::Form(vec![
        Field::new("history-summary", "记录", FieldValue::readonly_text(&entry.summary(), false)),
        Field::new("history-request", "请求", FieldValue::readonly_text(&clip(&entry.request), true)),
        Field::new("history-response", "响应", FieldValue::readonly_text(&clip(&entry.response), true)),
    ])
}

/// 保存记录查询页：官方是独立的「保存记录查询」对话框，
/// 这里做成工具窗的第三个标签页，能列出全部接口的记录。
pub fn record_list(records: &[crate::debug::SavedRecord]) -> View {
    if records.is_empty() {
        return View::message("还没有保存记录。在调试台发送请求后点「保存记录」。")
            .button(Button::new("refresh", "刷新").icon("refresh"));
    }
    let items: Vec<ListItem> = records
        .iter()
        .map(|record| {
            ListItem::new(&format!("rec:{}:{}", record.key, record.status), &record.summary())
                .icon("method")
                .detail(&format!("请求 {} B · 响应 {} B", record.request.len(), record.response.len()))
        })
        .collect();
    View::new(Body::List(items))
        .button(Button::new("refresh", "刷新").icon("refresh"))
        .status(&format!("共 {} 条记录", records.len()))
}
