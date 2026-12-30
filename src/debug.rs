//! 本地调试台：把接口参数变成可编辑的请求，发出去后保留响应与历史。
//! 请求参数按官方六类页签保存，历史同时记录完整请求快照，便于一键回填。

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use openidea_plugin::{Error, HttpRequest, host};
use serde_json::{Value, json};

use crate::scan::{Api, ClassInfo, Param, ParamKind, body_schema};

/// 调试环境选择放插件存储，避免为了切换环境频繁改设置页。
pub const ENV_KEY: &str = "apipost.debugEnv";
const ENV_DEFAULT_MARKER: &str = "__default__";
/// 默认环境不拼接任何前缀，直接使用 Host 输入框。
pub const DEFAULT_ENV: &str = "默认环境";

/// 官方参数页签对应的数据表。Path/Query/Header/Cookie 都允许临时追加行。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKind {
    Header,
    Query,
    Path,
    Cookie,
    FormData,
    Urlencoded,
}

/// 一行请求参数；表单文件行沿用同一结构，用 `file` 区分值列含义。
#[derive(Clone, Debug)]
pub struct Row {
    pub key: String,
    pub value: String,
    pub ty: String,
    pub required: bool,
    pub description: String,
    pub file: bool,
    /// 参数前的勾选框；取消勾选的行保留在表格里，但发送和上传时忽略。
    pub enabled: bool,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            key: String::new(),
            value: String::new(),
            ty: String::new(),
            required: false,
            description: String::new(),
            file: false,
            enabled: true,
        }
    }
}

impl Row {
    fn from_param(param: &Param) -> Self {
        Self {
            key: param.name.clone(),
            value: sample_value(param),
            ty: type_name(&param.ty),
            required: param.required,
            description: param.description.clone(),
            file: param.kind == ParamKind::Part,
            enabled: true,
        }
    }

    fn blank() -> Self {
        Self { ty: "string".into(), ..Self::default() }
    }

    fn to_json(&self) -> Value {
        json!({
            "key": self.key,
            "value": if self.file || is_sensitive_name(&self.key) { "" } else { &self.value },
            "type": self.ty,
            "required": self.required,
            "description": self.description,
            "file": self.file,
            "enabled": self.enabled,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            key: value.get("key").and_then(Value::as_str).unwrap_or_default().to_string(),
            value: value.get("value").and_then(Value::as_str).unwrap_or_default().to_string(),
            ty: value.get("type").and_then(Value::as_str).unwrap_or("string").to_string(),
            required: value.get("required").and_then(Value::as_bool).unwrap_or(false),
            description: value.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
            file: value.get("file").and_then(Value::as_bool).unwrap_or(false),
            enabled: value.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        })
    }
}

/// Body 页签的四种模式，与官方 none/form-data/urlencoded/raw 对齐。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BodyMode {
    #[default]
    None,
    FormData,
    Urlencoded,
    Raw,
}

impl BodyMode {
    pub fn from_button(id: &str) -> Option<Self> {
        match id {
            "body:none" => Some(Self::None),
            "body:form" => Some(Self::FormData),
            "body:urlencoded" => Some(Self::Urlencoded),
            "body:raw" => Some(Self::Raw),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::FormData => "form-data",
            Self::Urlencoded => "urlencoded",
            Self::Raw => "raw",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "form-data" => Self::FormData,
            "urlencoded" => Self::Urlencoded,
            "raw" => Self::Raw,
            _ => Self::None,
        }
    }
}

/// raw 模式下用于选择语法和 Content-Type 的子类型。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RawKind {
    #[default]
    Json,
    Xml,
    Html,
    Text,
}

impl RawKind {
    pub fn from_button(id: &str) -> Option<Self> {
        match id {
            "raw:json" => Some(Self::Json),
            "raw:xml" => Some(Self::Xml),
            "raw:html" => Some(Self::Html),
            "raw:text" => Some(Self::Text),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Xml => "xml",
            Self::Html => "html",
            Self::Text => "text",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "xml" => Self::Xml,
            "html" => Self::Html,
            "text" => Self::Text,
            _ => Self::Json,
        }
    }

    fn content_type(self) -> &'static str {
        match self {
            Self::Json => "application/json",
            Self::Xml => "application/xml",
            Self::Html => "text/html",
            Self::Text => "text/plain",
        }
    }
}

/// 一个接口的调试草稿。行数据按页签分开，发送时由所选 Body 模式决定取哪一组。
#[derive(Clone, Debug)]
pub struct Draft {
    pub headers: Vec<Row>,
    pub query: Vec<Row>,
    pub path: Vec<Row>,
    pub cookies: Vec<Row>,
    pub form: Vec<Row>,
    pub urlencoded: Vec<Row>,
    pub body: String,
    pub body_mode: BodyMode,
    pub raw_kind: RawKind,
    pub host: String,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            headers: Vec::new(),
            query: Vec::new(),
            path: Vec::new(),
            cookies: Vec::new(),
            form: Vec::new(),
            urlencoded: Vec::new(),
            body: String::new(),
            body_mode: BodyMode::None,
            raw_kind: RawKind::Json,
            host: crate::http_file::default_host(),
        }
    }
}

impl Draft {
    pub fn rows(&self, kind: RowKind) -> &[Row] {
        match kind {
            RowKind::Header => &self.headers,
            RowKind::Query => &self.query,
            RowKind::Path => &self.path,
            RowKind::Cookie => &self.cookies,
            RowKind::FormData => &self.form,
            RowKind::Urlencoded => &self.urlencoded,
        }
    }

    pub fn rows_mut(&mut self, kind: RowKind) -> &mut Vec<Row> {
        match kind {
            RowKind::Header => &mut self.headers,
            RowKind::Query => &mut self.query,
            RowKind::Path => &mut self.path,
            RowKind::Cookie => &mut self.cookies,
            RowKind::FormData => &mut self.form,
            RowKind::Urlencoded => &mut self.urlencoded,
        }
    }

    fn all_rows_mut(&mut self) -> [&mut Vec<Row>; 6] {
        [&mut self.headers, &mut self.query, &mut self.path, &mut self.cookies, &mut self.form, &mut self.urlencoded]
    }

    /// 每个空表也放一行空白行，编辑后自动留出下一行，和官方表格的追加体验一致。
    pub fn normalize(&mut self) {
        for rows in self.all_rows_mut() {
            ensure_blank_row(rows);
        }
    }

    pub fn redacted(&self) -> Self {
        let mut draft = self.clone();
        for rows in draft.all_rows_mut() {
            for row in rows {
                if row.file || is_sensitive_name(&row.key) {
                    row.value.clear();
                }
            }
        }
        if body_is_sensitive(&draft.body) {
            draft.body.clear();
        }
        draft
    }

    /// 手动接口上传复用扫描接口的协议生成链路，参数来源于当前草稿。
    pub fn to_params(&self) -> Vec<Param> {
        let mut params = Vec::new();
        let mut append = |rows: &[Row], kind: ParamKind| {
            for row in rows.iter().filter(|row| row.enabled && !row.key.trim().is_empty()) {
                params.push(Param {
                    name: row.key.clone(),
                    ty: row.ty.clone(),
                    kind: if row.file { ParamKind::Part } else { kind },
                    required: row.required,
                    description: row.description.clone(),
                    order: params.len(),
                });
            }
        };
        append(&self.path, ParamKind::Path);
        append(&self.query, ParamKind::Query);
        append(&self.headers, ParamKind::Header);
        append(&self.cookies, ParamKind::Cookie);
        match self.body_mode {
            BodyMode::FormData => append(&self.form, ParamKind::Form),
            BodyMode::Urlencoded => append(&self.urlencoded, ParamKind::Form),
            BodyMode::Raw => {
                if !self.body.is_empty() {
                    params.push(Param {
                        name: "body".into(),
                        ty: "String".into(),
                        kind: ParamKind::Body,
                        required: true,
                        description: String::new(),
                        order: params.len(),
                    });
                }
            }
            BodyMode::None => {}
        }
        params
    }

    fn to_json(&self) -> Value {
        json!({
            "headers": self.headers.iter().map(Row::to_json).collect::<Vec<_>>(),
            "query": self.query.iter().map(Row::to_json).collect::<Vec<_>>(),
            "path": self.path.iter().map(Row::to_json).collect::<Vec<_>>(),
            "cookies": self.cookies.iter().map(Row::to_json).collect::<Vec<_>>(),
            "form": self.form.iter().map(Row::to_json).collect::<Vec<_>>(),
            "urlencoded": self.urlencoded.iter().map(Row::to_json).collect::<Vec<_>>(),
            "body": if body_is_sensitive(&self.body) { "" } else { &self.body },
            "body_mode": self.body_mode.name(),
            "raw_kind": self.raw_kind.name(),
            "host": self.host,
        })
    }

    /// 手动接口的请求配置只留参数结构；令牌和文件路径不写插件存储。
    pub fn to_storage_json(&self) -> String {
        self.redacted().to_json().to_string()
    }

    pub fn from_storage_json(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        Some(Self::from_json(&value))
    }

    fn from_json(value: &Value) -> Self {
        let rows = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Row::from_json).collect())
                .unwrap_or_default()
        };
        let mut draft = Self {
            headers: rows("headers"),
            query: rows("query"),
            path: rows("path"),
            cookies: rows("cookies"),
            form: rows("form"),
            urlencoded: rows("urlencoded"),
            body: value.get("body").and_then(Value::as_str).unwrap_or_default().to_string(),
            body_mode: BodyMode::from_name(value.get("body_mode").and_then(Value::as_str).unwrap_or("none")),
            raw_kind: RawKind::from_name(value.get("raw_kind").and_then(Value::as_str).unwrap_or("json")),
            host: value
                .get("host")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(crate::http_file::default_host),
        };
        draft.normalize();
        draft
    }
}

/// 一次发送的结果，渲染详情页时只读。
#[derive(Clone, Debug)]
pub struct Exchange {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub bytes: Vec<u8>,
}

impl Exchange {
    pub fn pretty_body(&self) -> String {
        serde_json::from_str::<Value>(&self.body)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| self.body.clone())
    }
}

/// 一条发送历史，保留草稿以便用户从旧请求继续编辑。
#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub time: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub request: String,
    pub response: String,
    pub draft: Draft,
}

impl HistoryEntry {
    pub fn summary(&self) -> String {
        format!("{} · {} {} · HTTP {}", self.time, self.method, self.url, self.status)
    }

    fn to_json(&self) -> Value {
        json!({
            "time": self.time,
            "method": self.method,
            "url": redact_url(&self.url),
            "status": self.status,
            "request": redact_request(&self.request),
            "response": if body_is_sensitive(&self.response) { "[响应含敏感字段，已隐藏]" } else { &self.response },
            "draft": self.draft.redacted().to_json(),
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            time: value.get("time").and_then(Value::as_str).unwrap_or("较早记录").to_string(),
            method: value.get("method")?.as_str()?.to_string(),
            url: value.get("url")?.as_str()?.to_string(),
            status: u16::try_from(value.get("status")?.as_u64()?).ok()?,
            request: value.get("request").and_then(Value::as_str).unwrap_or_default().to_string(),
            response: value.get("response").and_then(Value::as_str).unwrap_or_default().to_string(),
            draft: value.get("draft").map(Draft::from_json).unwrap_or_default(),
        })
    }
}

/// 当前项目的调试状态：草稿按接口 key 缓存，响应留在内存里。
#[derive(Default)]
pub struct Debugger {
    drafts: HashMap<String, Draft>,
    pub last: Option<(String, Exchange)>,
    /// 每个接口最近 20 次请求，key 是接口 key。
    history: HashMap<String, Vec<HistoryEntry>>,
    /// 手工保存的请求/响应记录，按时间倒序，key 是接口 key。
    saved: Vec<SavedRecord>,
}

/// 一条保存记录：官方插件的「保存入参出参」，这里存方法、地址和请求/响应文本。
#[derive(Clone, Debug)]
pub struct SavedRecord {
    pub key: String,
    pub method: String,
    pub url: String,
    pub request: String,
    pub response: String,
    pub status: u16,
}

impl SavedRecord {
    pub fn summary(&self) -> String {
        format!("{} {} · HTTP {}", self.method, self.url, self.status)
    }

    /// 转成可写盘的 JSON，手工拼字段避免为这一个结构引入 serde 派生依赖。
    fn to_json(&self) -> Value {
        json!({
            "key": self.key,
            "method": self.method,
            "url": redact_url(&self.url),
            "request": redact_request(&self.request),
            "response": if body_is_sensitive(&self.response) { "[响应含敏感字段，已隐藏]" } else { &self.response },
            "status": self.status,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            key: value.get("key")?.as_str()?.to_string(),
            method: value.get("method")?.as_str()?.to_string(),
            url: value.get("url")?.as_str()?.to_string(),
            request: value.get("request")?.as_str()?.to_string(),
            response: value.get("response")?.as_str()?.to_string(),
            status: u16::try_from(value.get("status")?.as_u64()?).ok()?,
        })
    }
}

impl Debugger {
    pub fn has_draft(&self, key: &str) -> bool {
        self.drafts.contains_key(key)
    }

    pub fn draft(&self, key: &str, api: &Api, classes: &HashMap<String, ClassInfo>) -> Draft {
        if let Some(d) = self.drafts.get(key) {
            return d.clone();
        }
        let mut d = Draft::default();
        for param in &api.params {
            let row = Row::from_param(param);
            match param.kind {
                ParamKind::Path => d.path.push(row),
                ParamKind::Query => d.query.push(row),
                ParamKind::Header => d.headers.push(row),
                ParamKind::Cookie => d.cookies.push(row),
                ParamKind::Form => {
                    d.form.push(row.clone());
                    d.urlencoded.push(row);
                }
                ParamKind::Part => d.form.push(row),
                ParamKind::Body => {}
            }
        }
        add_path_placeholders(api, &mut d.path);
        d.body_mode = default_body_mode(api);
        d.body = default_body(api, classes, d.body_mode);
        d.raw_kind = default_raw_kind(api);
        d.normalize();
        d
    }

    pub fn remember(&mut self, key: &str, mut draft: Draft) {
        draft.normalize();
        self.drafts.insert(key.to_string(), draft);
    }

    /// 保存一条请求/响应记录，写到项目 `.apipost/records` 下，方便事后查询。
    pub fn save_record(&mut self, key: &str, api: &Api, draft: &Draft, ex: &Exchange) -> Result<(), Error> {
        let record = SavedRecord {
            key: key.to_string(),
            method: ex.method.clone(),
            url: ex.url.clone(),
            request: request_text(api, draft),
            response: ex.pretty_body(),
            status: ex.status,
        };
        self.saved.retain(|r| r.key != key);
        self.saved.insert(0, record);
        self.saved.truncate(100);
        Ok(())
    }

    /// 全部保存记录，按时间倒序，供「记录」标签页展示。
    pub fn all_records(&self) -> Vec<SavedRecord> {
        self.saved.clone()
    }

    /// 把记录写到项目内的 `.apipost/records.json`，方便事后用编辑器查看。
    pub fn write_records(&self, project: &openidea_plugin::Project) -> Result<(), Error> {
        let list: Vec<Value> = self.saved.iter().map(SavedRecord::to_json).collect();
        let text = serde_json::to_string_pretty(&Value::Array(list))
            .map_err(|e| Error::Failed(format!("序列化记录失败：{e}")))?;
        project.write_file(".apipost/records.json", &text)
    }

    /// 记录查询必须能在插件重载后恢复，而不只显示本次运行内存中的记录。
    pub fn load_records(&mut self, project: &openidea_plugin::Project) {
        let Ok(text) = project.read_file(".apipost/records.json") else { return };
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) else { return };
        self.saved = items.iter().filter_map(SavedRecord::from_json).take(100).collect();
    }

    pub fn history(&self, key: &str) -> Vec<HistoryEntry> {
        self.history.get(key).cloned().unwrap_or_default()
    }

    pub fn clear_private_data(&mut self) {
        self.drafts.clear();
        self.history.clear();
        self.saved.clear();
        self.last = None;
    }

    pub fn restore_history(&mut self, key: &str, index: usize) -> bool {
        let Some(entry) = self.history.get(key).and_then(|list| list.get(index)).cloned() else { return false };
        self.drafts.insert(key.to_string(), entry.draft);
        true
    }

    pub fn send(
        &mut self,
        key: &str,
        api: &Api,
        draft: &Draft,
        project: Option<&openidea_plugin::Project>,
    ) -> Result<Exchange, Error> {
        // 环境变量只做一次替换，避免用户值里恰好含 `{{x}}` 时被二次展开
        let vars = environment();
        let url = expand(&build_url(api, draft), &vars);
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(Error::Invalid("调试地址必须以 http:// 或 https:// 开头".into()));
        }
        let mut req = HttpRequest { method: api.method.clone(), url: url.clone(), ..HttpRequest::default() };
        req.timeout_ms = Some(20_000);
        req.headers = request_headers(draft, &vars);
        // @RequestPart 和 @ModelAttribute 都收在 FormData 表中，具体编码由 Body 模式决定。
        match draft.body_mode {
            BodyMode::FormData => {
                let boundary = "----ApipostHelperBoundary";
                let mut body: Vec<u8> = Vec::new();
                for row in draft.form.iter().filter(|row| row.enabled && !row.key.trim().is_empty()) {
                    if row.file && !row.value.trim().is_empty() {
                        let bytes = read_project_file(project, &row.value)?;
                        let file_name = row.value.rsplit('/').next().unwrap_or(&row.value);
                        let part_name = multipart_token(&row.key)?;
                        let file_name = multipart_token(file_name)?;
                        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
                        body.extend_from_slice(
                            format!(
                                "Content-Disposition: form-data; name=\"{}\"; filename=\"{file_name}\"\r\n",
                                part_name
                            )
                            .as_bytes(),
                        );
                        body.extend_from_slice(
                            format!("Content-Type: {}\r\n\r\n", content_type_of(file_name)).as_bytes(),
                        );
                        body.extend_from_slice(&bytes);
                        body.extend_from_slice(b"\r\n");
                    } else if !row.value.is_empty() {
                        let part_name = multipart_token(&row.key)?;
                        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
                        body.extend_from_slice(
                            format!(
                                "Content-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n",
                                part_name,
                                expand(&row.value, &vars)
                            )
                            .as_bytes(),
                        );
                    }
                }
                body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
                req.headers.push(("Content-Type".into(), format!("multipart/form-data; boundary={boundary}")));
                req.body = Some(body);
            }
            BodyMode::Urlencoded => {
                let form: Vec<String> = draft
                    .urlencoded
                    .iter()
                    .filter(|row| row.enabled && !row.key.trim().is_empty() && !row.value.is_empty())
                    .map(|row| format!("{}={}", url_encode(&row.key), url_encode(&expand(&row.value, &vars))))
                    .collect();
                if !form.is_empty() {
                    req.headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
                    req.body = Some(form.join("&").into_bytes());
                }
            }
            BodyMode::Raw => {
                if !draft.body.is_empty() {
                    req.headers.push(("Content-Type".into(), draft.raw_kind.content_type().into()));
                    req.body = Some(expand(&draft.body, &vars).into_bytes());
                }
            }
            BodyMode::None => {}
        }
        let res = host::fetch(&req)?;
        // 先取文本再移动 headers，避免部分移动后继续借用整个结构
        let body = res.text();
        let exchange = Exchange {
            method: api.method.clone(),
            url,
            status: res.status,
            headers: res.headers,
            body,
            bytes: res.body,
        };
        self.last = Some((key.to_string(), exchange.clone()));
        let entry = HistoryEntry {
            time: now_text(),
            method: exchange.method.clone(),
            url: exchange.url.clone(),
            status: exchange.status,
            request: request_text(api, draft),
            response: exchange.pretty_body(),
            draft: draft.clone(),
        };
        // 历史会写入插件私有目录，内存保留完整草稿，落盘先裁掉敏感值。
        let list = self.history.entry(key.to_string()).or_default();
        list.insert(0, entry);
        list.truncate(20);
        self.save_history();
        Ok(exchange)
    }

    /// 历史很小，直接写 JSON；失败不影响发送结果。
    fn save_history(&self) {
        let Ok(dir) = host::fs::plugin_dir() else { return };
        let path = format!("{dir}/debug-history.json");
        let map: HashMap<&str, Vec<Value>> = self
            .history
            .iter()
            .map(|(key, list)| (key.as_str(), list.iter().map(HistoryEntry::to_json).collect()))
            .collect();
        let Ok(text) = serde_json::to_string(&map) else { return };
        // 插件目录下的文件无需额外授权；写失败只影响历史，不影响请求本身。
        let _ = host::fs::write_file(&path, &text);
    }

    pub fn load_history(&mut self) {
        let Ok(dir) = host::fs::plugin_dir() else { return };
        let path = format!("{dir}/debug-history.json");
        let Ok(text) = host::fs::read_file(&path) else { return };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else { return };
        let mut history = HashMap::new();
        for (key, value) in map {
            let Some(items) = value.as_array() else { continue };
            let entries: Vec<HistoryEntry> = items.iter().filter_map(HistoryEntry::from_json).take(20).collect();
            if !entries.is_empty() {
                history.insert(key, entries);
            }
        }
        self.history = history;
    }
}

fn ensure_blank_row(rows: &mut Vec<Row>) {
    if !rows.last().is_some_and(|row| row.key.is_empty() && row.value.is_empty()) {
        rows.push(Row::blank());
    }
}

/// 历史和保存记录可能落盘，常见敏感字段不写明文。
fn is_sensitive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["authorization", "cookie", "token", "password", "secret", "api-key", "api_key", "apikey"]
        .iter()
        .any(|part| lower.contains(part))
}

/// 落盘文本里敏感值统一替换成这个占位，和头部、地址栏的写法保持一致。
const REDACTED: &str = "[已隐藏]";

/// 表单行落盘前的取值：键名敏感的字段只留占位，
/// 否则 urlencoded / form-data 拼出来的 `password=值` 会绕过只认 JSON 引号形式的脱敏。
fn persistable_row_value(row: &Row) -> String {
    if row.file || is_sensitive_name(&row.key) {
        REDACTED.to_string()
    } else {
        row.value.clone()
    }
}

fn body_is_sensitive(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    ["\"password\"", "\"token\"", "\"secret\"", "\"authorization\"", "\"api_key\"", "\"apikey\"", "\"access_token\"", "\"refresh_token\""]
        .iter()
        .any(|part| lower.contains(part))
}

/// 表单体（`password=值`、`password: 值`）逐对隐藏敏感值并保留字段名，
/// 早期只匹配带引号的 JSON 字段名，urlencoded 和 multipart 的明文会直接落盘。
/// 按对处理而不是整段替换，用户回看记录时仍能看出当时带了哪些参数。
fn redact_body_pairs(body: &str) -> Option<String> {
    if body_is_sensitive(body) {
        return None;
    }
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while !rest.is_empty() {
        let (pair, rest_next) = match rest.find(['&', '\n', '\r', ';', ',']) {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, ""),
        };
        let hidden = pair
            .split_once('=')
            .or_else(|| pair.split_once(':'))
            .filter(|(name, _)| is_sensitive_name(name.trim().trim_matches('"')))
            .map(|(name, _)| format!("{name}={REDACTED}"));
        out.push_str(hidden.as_deref().unwrap_or(pair));
        // 分隔符原样保留，urlencoded 用 `&`、form-data 用换行。
        let cut = rest_next.len()
            - rest_next
                .trim_start_matches(['&', '\n', '\r', ';', ','])
                .len();
        out.push_str(&rest_next[..cut]);
        rest = &rest_next[cut..];
    }
    Some(out)
}

fn redact_request(text: &str) -> String {
    let (head, body) = text.split_once("\n\n").unwrap_or((text, ""));
    let safe_head = head
        .lines()
        .map(|line| {
            if let Some((name, _)) = line.split_once(':') {
                if is_sensitive_name(name) {
                    return format!("{name}: {REDACTED}");
                }
            }
            if let Some((method, url)) = line.split_once(' ') {
                if ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"].contains(&method) {
                    return format!("{method} {}", redact_url(url));
                }
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    match redact_body_pairs(body).as_deref() {
        Some("") => safe_head,
        Some(redacted) => format!("{safe_head}\n\n{redacted}"),
        None => format!("{safe_head}\n\n[请求体含敏感字段，已隐藏]"),
    }
}

fn redact_url(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else { return url.to_string() };
    let parts = query
        .split('&')
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            if is_sensitive_name(key) { format!("{key}={REDACTED}") } else { format!("{key}={value}") }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{base}?{parts}")
}

fn add_path_placeholders(api: &Api, rows: &mut Vec<Row>) {
    let mut rest = api.path.as_str();
    while let Some(start) = rest.find('{') {
        let Some(end_rel) = rest[start + 1..].find('}') else { break };
        let end = start + 1 + end_rel;
        let name = rest[start + 1..end].trim();
        if !name.is_empty() && !rows.iter().any(|row| row.key == name) {
            rows.push(Row { key: name.to_string(), ty: "string".into(), required: true, ..Row::default() });
        }
        rest = &rest[end + 1..];
    }
}

fn default_body_mode(api: &Api) -> BodyMode {
    if api.params.iter().any(|param| param.kind == ParamKind::Part) {
        BodyMode::FormData
    } else if api.params.iter().any(|param| param.kind == ParamKind::Form) {
        BodyMode::Urlencoded
    } else if api.params.iter().any(|param| param.kind == ParamKind::Body) {
        BodyMode::Raw
    } else {
        BodyMode::None
    }
}

fn default_raw_kind(api: &Api) -> RawKind {
    let Some(body) = api.params.iter().find(|param| param.kind == ParamKind::Body) else { return RawKind::Json };
    let ty = body.ty.to_ascii_lowercase();
    if ty.contains("string") {
        RawKind::Text
    } else if ty.contains("xml") {
        RawKind::Xml
    } else {
        RawKind::Json
    }
}

fn type_name(ty: &str) -> String {
    let lower = ty.to_ascii_lowercase();
    if lower.contains("bool") {
        "boolean".into()
    } else if lower.contains("int") || lower.contains("long") || lower.contains("short") {
        "integer".into()
    } else if lower.contains("double") || lower.contains("float") || lower.contains("decimal") {
        "number".into()
    } else if lower.contains("list") || lower.contains("set") || lower.ends_with("[]") {
        "array".into()
    } else if lower.contains('.') || lower.contains("object") {
        "object".into()
    } else {
        "string".into()
    }
}

fn sample_value(param: &Param) -> String {
    let ty = param.ty.to_ascii_lowercase();
    if ty.contains("int") || ty.contains("long") || ty.contains("short") || ty.contains("bigdecimal") {
        "0".into()
    } else if ty.contains("bool") {
        "true".into()
    } else if ty.contains("double") || ty.contains("float") {
        "0.0".into()
    } else if ty.contains("date") || ty.contains("time") {
        "2024-01-01 00:00:00".into()
    } else {
        String::new()
    }
}

/// 设置里的环境变量：每行 `Name=value`，忽略空行和注释。
fn environment() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(raw) = host::setting_string("environment") else { return out };
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                out.insert(key.to_string(), value.trim().to_string());
            }
        }
    }
    out
}

/// 把 `{{Name}}` 换成环境变量值；找不到的占位符原样保留，
/// 这样用户能看出是变量名写错，而不是被静默清空。
fn expand(text: &str, vars: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(end_rel) = rest[start + 2..].find("}}") else { break };
        let end = start + 2 + end_rel;
        out.push_str(&rest[..start]);
        let name = rest[start + 2..end].trim();
        match vars.get(name) {
            Some(value) => out.push_str(value),
            None => out.push_str(&rest[start..end + 2]),
        }
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    out
}

/// 请求体默认值：和生成 `.http` 时一致，只展开一层 DTO。
fn default_body(api: &Api, classes: &HashMap<String, ClassInfo>, mode: BodyMode) -> String {
    if mode != BodyMode::Raw {
        return String::new();
    }
    let Some(body) = api.params.iter().find(|param| param.kind == ParamKind::Body) else { return String::new() };
    if body.ty.contains("String") {
        return String::new();
    }
    body_schema(api, classes).0.to_string()
}

/// 调试环境列表：每行 `环境名=前缀地址`。
pub fn debug_envs() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(raw) = host::setting_string("debugEnvs") else { return out };
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, url)) = line.split_once('=') {
            let (name, url) = (name.trim().to_string(), url.trim().to_string());
            if !name.is_empty() && !url.is_empty() {
                out.push((name, url));
            }
        }
    }
    out
}

/// 当前调试环境名称；树工具栏和调试台共用同一份选择。
pub fn selected_env_name() -> String {
    let configured = host::setting_string("debugEnv").unwrap_or_default().trim().to_string();
    let stored = host::storage::get(ENV_KEY).ok().flatten().unwrap_or_default();
    if stored.is_empty() {
        return env_or_default(&configured);
    }
    // 新格式带上了选择时的设置页快照：之后在设置页改“当前调试环境”时，
    // 应以设置页为准，否则旧的“默认环境”标记会永远压住设置项。
    if let Ok(value) = serde_json::from_str::<Value>(&stored) {
        if let (Some(env), Some(base)) = (
            value.get("env").and_then(Value::as_str),
            value.get("base").and_then(Value::as_str),
        ) {
            if base.trim() == configured {
                return env_or_default(env);
            }
            return env_or_default(&configured);
        }
    }
    // 兼容旧版纯字符串存储；旧默认标记不再覆盖设置页里显式配置的环境。
    if stored == ENV_DEFAULT_MARKER {
        return env_or_default(&configured);
    }
    if !configured.is_empty() && configured != stored {
        return configured;
    }
    env_or_default(&stored)
}

fn env_or_default(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name == ENV_DEFAULT_MARKER {
        DEFAULT_ENV.into()
    } else {
        name.to_string()
    }
}

pub fn set_selected_env(name: &str) -> Result<(), Error> {
    let base = host::setting_string("debugEnv").unwrap_or_default().trim().to_string();
    let value = if name == DEFAULT_ENV { ENV_DEFAULT_MARKER } else { name };
    let stored = json!({ "env": value, "base": base }).to_string();
    host::storage::set(ENV_KEY, &stored)
}

fn current_env_prefix() -> Option<String> {
    let name = selected_env_name();
    if name == DEFAULT_ENV {
        return None;
    }
    debug_envs().into_iter().find(|(env, _)| env == &name).map(|(_, url)| url)
}

fn build_url(api: &Api, draft: &Draft) -> String {
    let mut path = api.path.clone();
    for row in &draft.path {
        // 空值保留 `{变量}` 占位，和页面地址栏预览保持一致，避免把路径拼出双斜杠。
        if !row.enabled || row.key.trim().is_empty() || row.value.is_empty() {
            continue;
        }
        path = path.replace(&format!("{{{}}}", row.key), &row.value);
    }
    // 选了调试环境就用环境的前缀地址，没选才用表单里的 Host。
    let host = match current_env_prefix() {
        Some(prefix) => prefix.trim().trim_end_matches('/').to_string(),
        None => draft.host.trim().trim_end_matches('/').to_string(),
    };
    let mut url = format!("{host}{path}");
    let query: Vec<String> = draft
        .query
        .iter()
        .filter(|row| row.enabled && !row.key.trim().is_empty())
        .filter_map(|row| {
            if row.value.is_empty() && !row.required {
                return None;
            }
            Some(format!("{}={}", row.key, url_encode(&row.value)))
        })
        .collect();
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.join("&"));
    }
    url
}

/// 页面需要在不发送的情况下展示/复制最终地址，展开环境变量后返回。
pub fn request_url(api: &Api, draft: &Draft) -> String {
    expand(&build_url(api, draft), &environment())
}

fn request_headers(draft: &Draft, vars: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    for row in draft.headers.iter().filter(|row| row.enabled && !row.key.trim().is_empty() && !row.value.is_empty()) {
        headers.push((row.key.clone(), expand(&row.value, vars)));
    }
    let cookies: Vec<String> = draft
        .cookies
        .iter()
        .filter(|row| row.enabled && !row.key.trim().is_empty() && !row.value.is_empty())
        .map(|row| format!("{}={}", row.key, expand(&row.value, vars)))
        .collect();
    if !cookies.is_empty() {
        headers.push(("Cookie".into(), cookies.join("; ")));
    }
    // 全局 Header 在设置里配置，调试时也应当生效。
    for line in crate::http_file::global_header_lines() {
        if let Some((key, value)) = line.split_once(':') {
            headers.push((key.trim().to_string(), expand(value.trim(), vars)));
        }
    }
    // 认证 Header 单独配置，优先级低于参数里显式填的同名 Header。
    if let Some(raw) = host::setting_string("authHeader") {
        if let Some((key, value)) = raw.split_once(':') {
            let key = key.trim();
            if !key.is_empty() && !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case(key)) {
                headers.push((key.to_string(), expand(value.trim(), vars)));
            }
        }
    }
    if let Some(kind) = host::setting_string("authType") {
        let value = host::setting_string("authValue").unwrap_or_default();
        if !value.trim().is_empty() && !headers.iter().any(|(key, _)| key.eq_ignore_ascii_case("authorization")) {
            let header = match kind.trim() {
                "basic" => format!("Basic {}", base64(value.trim().as_bytes())),
                "bearer" => format!("Bearer {}", value.trim()),
                _ => String::new(),
            };
            if !header.is_empty() {
                headers.push(("Authorization".into(), header));
            }
        }
    }
    headers
}

/// 记录里的请求文本：方法、地址、头和体，便于回看当时发了什么。
/// `redact` 为真时敏感值只留占位：落盘（记录、历史）必须为真，界面预览为假以免看不到实际要发的值。
fn request_text_inner(api: &Api, draft: &Draft, redact: bool) -> String {
    let vars = environment();
    let mut out = format!("{} {}\n", api.method, redact_url(&expand(&build_url(api, draft), &vars)));
    // 保存记录可能写入项目文件，认证头与 Cookie 不应落盘；界面预览要照常显示。
    let headers: Vec<(String, String)> = request_headers(draft, &vars)
        .into_iter()
        .filter(|(key, _)| {
            !redact
                || !matches!(
                    key.to_ascii_lowercase().as_str(),
                    "authorization" | "cookie" | "proxy-authorization" | "x-api-key"
                )
        })
        .collect();
    if !headers.is_empty() {
        out.push('\n');
        out.push_str(&headers.iter().map(|(key, value)| format!("{key}: {value}")).collect::<Vec<_>>().join("\n"));
    }
    let body = match draft.body_mode {
        BodyMode::Raw => expand(&draft.body, &vars),
        BodyMode::Urlencoded => draft
            .urlencoded
            .iter()
            .filter(|row| row.enabled && !row.key.trim().is_empty() && !row.value.is_empty())
            .map(|row| {
                // 记录会写进项目文件，敏感行只留占位，不能等落盘后再靠 JSON 字段名兜底。
                let value = if redact && is_sensitive_name(&row.key) {
                    REDACTED.to_string()
                } else {
                    url_encode(&expand(&row.value, &vars))
                };
                format!("{}={}", url_encode(&row.key), value)
            })
            .collect::<Vec<_>>()
            .join("&"),
        BodyMode::FormData => draft
            .form
            .iter()
            .filter(|row| row.enabled && !row.key.trim().is_empty())
            .map(|row| {
                // 文件行落盘只留占位，避免把项目内路径写进记录；敏感行同理。
                let value = if redact { persistable_row_value(row) } else { row.value.clone() };
                format!("{}={}", row.key, value)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        BodyMode::None => String::new(),
    };
    if !body.is_empty() {
        out.push_str("\n\n");
        out.push_str(&body);
    }
    out
}

/// 落盘用的请求文本：敏感字段一律隐藏，供保存记录和发送历史使用。
pub fn request_text(api: &Api, draft: &Draft) -> String {
    request_text_inner(api, draft, true)
}

/// 界面预览用的请求文本：保留真实取值，用户要核对即将发出的内容。
pub fn request_text_preview(api: &Api, draft: &Draft) -> String {
    request_text_inner(api, draft, false)
}

fn url_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn multipart_token(value: &str) -> Result<&str, Error> {
    if value.contains('\r') || value.contains('\n') || value.contains('"') {
        Err(Error::Invalid("表单字段名或文件名不能包含引号或换行".into()))
    } else {
        Ok(value)
    }
}

/// 读取项目内的文件作为上传内容；路径以项目根为基准，不允许越出项目。
fn read_project_file(project: Option<&openidea_plugin::Project>, path: &str) -> Result<Vec<u8>, Error> {
    let project = project.ok_or("先打开一个项目")?;
    let root = project.root()?;
    let root = root.trim_end_matches('/');
    let relative = if path.starts_with('/') {
        path.strip_prefix(&format!("{root}/")).ok_or("只能上传当前项目内的文件")?
    } else {
        path
    };
    if relative.is_empty() || relative.split('/').any(|part| part == ".." || part == ".") {
        return Err(Error::Invalid("文件路径必须位于当前项目内".into()));
    }
    project.read_bytes(relative)
}

/// 按扩展名猜 Content-Type，猜不到就按二进制流发。
fn content_type_of(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".pdf") {
        "application/pdf"
    } else if lower.ends_with(".json") {
        "application/json"
    } else if lower.ends_with(".txt") {
        "text/plain"
    } else {
        "application/octet-stream"
    }
}

/// 标准 base64，用于 Basic 认证。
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

/// 历史时间不引第三方日期库，直接由 Unix 秒换算 UTC 年月日。
fn now_text() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Howard Hinnant 的 civil_from_days 算法，避免为了格式化时间增加依赖。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    /// 登录接口：用户名和密码都走表单体，是最容易把凭据写进项目文件的场景。
    fn login_api() -> Api {
        Api {
            name: "login".into(),
            method: "POST".into(),
            path: "/api/login".into(),
            route_order: 0,
            source_span: None,
            path_ref: None,
            base_path: String::new(),
            summary: String::new(),
            description: String::new(),
            params: Vec::new(),
            returns: String::new(),
            returns_doc: String::new(),
            deprecated: false,
            ignored: false,
            class_name: "AuthController".into(),
            package: "demo".into(),
            file: "/project/AuthController.java".into(),
            line: 0,
            column: 0,
            manual_draft: None,
        }
    }

    fn row(key: &str, value: &str) -> Row {
        Row { key: key.into(), value: value.into(), ty: "string".into(), ..Row::default() }
    }

    /// urlencoded 表单体：用户名明文保留，密码必须被隐藏。
    fn urlencoded_draft() -> Draft {
        Draft {
            host: "http://localhost:8080".into(),
            body_mode: BodyMode::Urlencoded,
            urlencoded: vec![row("username", "alice"), row("password", "hunter2")],
            ..Draft::default()
        }
    }

    /// multipart 表单体：同一组字段走 form-data 分支。
    fn form_draft() -> Draft {
        Draft {
            host: "http://localhost:8080".into(),
            body_mode: BodyMode::FormData,
            form: vec![row("username", "alice"), row("password", "hunter2")],
            ..Draft::default()
        }
    }

    fn response() -> openidea_plugin::HttpResponse {
        openidea_plugin::HttpResponse { status: 200, headers: Vec::new(), body: b"{\"ok\":true}".to_vec() }
    }

    /// 发送链路要过宿主的三道检查：回环地址联网、插件目录读写。
    fn host_for_send() -> MockHost {
        let host = MockHost::install()
            .with_capabilities(&["project.read", "project.write", "storage", "secrets", "net:localhost"]);
        host.set_setting("defaultHost", "\"http://localhost:8080\"");
        host
    }

    /// 落盘文本里不能出现凭据明文，字段名要保留以便用户看出当时发了什么。
    fn assert_no_credential(text: &str, what: &str) {
        assert!(!text.contains("hunter2"), "{what} 泄露了密码明文：{text}");
        assert!(text.contains("password"), "{what} 应保留字段名：{text}");
    }

    #[test]
    fn urlencoded_request_text_hides_password() {
        let _host = MockHost::install();
        let text = request_text(&login_api(), &urlencoded_draft());
        assert_no_credential(&text, "urlencoded 请求文本");
        assert!(text.contains("username=alice"), "非敏感字段应原样保留：{text}");
    }

    #[test]
    fn multipart_request_text_hides_password() {
        let _host = MockHost::install();
        let text = request_text(&login_api(), &form_draft());
        assert_no_credential(&text, "form-data 请求文本");
        assert!(text.contains("username=alice"), "非敏感字段应原样保留：{text}");
    }

    #[test]
    fn saved_record_file_hides_urlencoded_password() {
        let host = MockHost::install();
        let project = host.invocation().project().expect("mock 默认带项目");
        let mut debugger = Debugger::default();
        let draft = urlencoded_draft();
        let exchange = Exchange {
            method: "POST".into(),
            url: "http://localhost:8080/api/login".into(),
            status: 200,
            headers: Vec::new(),
            body: "{\"ok\":true}".into(),
            bytes: Vec::new(),
        };
        debugger.save_record("k", &login_api(), &draft, &exchange).expect("保存记录");
        debugger.write_records(&project).expect("写记录文件");
        let text = project.read_file(".apipost/records.json").expect("读取记录文件");
        assert_no_credential(&text, "records.json");
    }

    #[test]
    fn saved_record_file_hides_multipart_password() {
        let host = MockHost::install();
        let project = host.invocation().project().expect("mock 默认带项目");
        let mut debugger = Debugger::default();
        let draft = form_draft();
        let exchange = Exchange {
            method: "POST".into(),
            url: "http://localhost:8080/api/login".into(),
            status: 200,
            headers: Vec::new(),
            body: "{\"ok\":true}".into(),
            bytes: Vec::new(),
        };
        debugger.save_record("k", &login_api(), &draft, &exchange).expect("保存记录");
        debugger.write_records(&project).expect("写记录文件");
        let text = project.read_file(".apipost/records.json").expect("读取记录文件");
        assert_no_credential(&text, "records.json");
    }

    #[test]
    fn history_file_hides_urlencoded_password() {
        let host = host_for_send();
        host.on_fetch(|_| Ok(response()));
        let mut debugger = Debugger::default();
        let draft = urlencoded_draft();
        debugger.send("k", &login_api(), &draft, None).expect("发送");
        let text = host::fs::read_file(&format!("{}/debug-history.json", host::fs::plugin_dir().unwrap()))
            .expect("读取历史文件");
        assert_no_credential(&text, "debug-history.json");
    }

    #[test]
    fn history_file_hides_multipart_password() {
        let host = host_for_send();
        host.on_fetch(|_| Ok(response()));
        let mut debugger = Debugger::default();
        let draft = form_draft();
        debugger.send("k", &login_api(), &draft, None).expect("发送");
        let text = host::fs::read_file(&format!("{}/debug-history.json", host::fs::plugin_dir().unwrap()))
            .expect("读取历史文件");
        assert_no_credential(&text, "debug-history.json");
    }

    /// 真实发出的请求不能被脱敏影响，否则登录会直接失败。
    #[test]
    fn sent_request_keeps_real_password() {
        let host = host_for_send();
        host.on_fetch(|_| Ok(response()));
        let mut debugger = Debugger::default();
        debugger.send("k", &login_api(), &urlencoded_draft(), None).expect("发送");
        let sent = host.requests();
        let body = String::from_utf8(sent[0].body.clone().unwrap_or_default()).expect("请求体");
        assert!(body.contains("password=hunter2"), "实际请求必须带真实密码：{body}");
    }

    /// 历史里的草稿用于一键回填，内存里保留明文，但落盘的 JSON 必须脱敏。
    #[test]
    fn persisted_history_draft_hides_password() {
        let host = host_for_send();
        host.on_fetch(|_| Ok(response()));
        let mut debugger = Debugger::default();
        debugger.send("k", &login_api(), &urlencoded_draft(), None).expect("发送");
        // 内存中的草稿仍可回填，不能被脱敏破坏。
        let entry = &debugger.history("k")[0];
        let kept = entry.draft.urlencoded.iter().find(|row| row.key == "password").expect("内存草稿保留密码");
        assert_eq!(kept.value, "hunter2", "内存草稿用于回填，需保留明文");
        // 落盘版本走 to_json，敏感值必须清空。
        let json = entry.to_json().to_string();
        assert!(!json.contains("hunter2"), "历史 JSON 泄露了密码：{json}");
    }

    /// 值里偶然出现敏感词不应整段隐藏，否则普通请求会被误伤。
    #[test]
    fn ordinary_body_is_not_hidden() {
        let _host = MockHost::install();
        let draft = Draft {
            host: "http://localhost:8080".into(),
            body_mode: BodyMode::Urlencoded,
            urlencoded: vec![row("note", "my token expired yesterday")],
            ..Draft::default()
        };
        let text = request_text(&login_api(), &draft);
        assert!(text.contains("note=my"), "普通字段应保留：{text}");
        assert!(!text.contains(REDACTED), "值里的敏感词不应触发整段隐藏：{text}");
    }

    /// 界面预览要显示真实取值，否则用户无法核对即将发出的请求。
    #[test]
    fn preview_text_keeps_real_values() {
        let _host = MockHost::install();
        let text = request_text_preview(&login_api(), &urlencoded_draft());
        assert!(text.contains("password=hunter2"), "预览应保留真实密码：{text}");
        assert!(!text.contains(REDACTED), "预览不应脱敏：{text}");
    }
}
