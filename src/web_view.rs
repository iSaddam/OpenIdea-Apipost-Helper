//! Web 工具窗的消息协议与状态序列化。
//! 页面只负责绘制，接口树、调试草稿和响应都由 Rust 侧统一提供，
//! 这样自动/手动两页与原有扫描、上传、历史能力保持同一份数据。

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use crate::debug::{BodyMode, Draft, Exchange, HistoryEntry, RawKind, Row};
use crate::scan::{Api, ManualApi};
use crate::{manual_view, view};

/// 自动接口树和手动接口树各自是一个 Web 视图。
pub const AUTO_VIEW: &str = "endpoints";
pub const MANUAL_VIEW: &str = "manual";

/// 参数行转成页面可直接消费的结构；文件名和值分开标记，
/// 前端才能把文件行渲染成选择器而不是普通输入框。
pub fn row_json(row: &Row) -> Value {
    json!({
        "key": row.key,
        "value": row.value,
        "type": row.ty,
        "required": row.required,
        "description": row.description,
        "file": row.file,
        "enabled": row.enabled,
    })
}

pub fn rows_json(rows: &[Row]) -> Vec<Value> {
    rows.iter().map(row_json).collect()
}

pub fn draft_json(draft: &Draft) -> Value {
    json!({
        "headers": rows_json(&draft.headers),
        "query": rows_json(&draft.query),
        "path": rows_json(&draft.path),
        "cookies": rows_json(&draft.cookies),
        "form": rows_json(&draft.form),
        "urlencoded": rows_json(&draft.urlencoded),
        "body": draft.body,
        "bodyMode": draft.body_mode.name(),
        "rawKind": draft.raw_kind.name(),
        "host": draft.host,
    })
}

/// 页面回传的草稿可能经过多次输入，缺失字段按空值处理；
/// 不能因为某一行格式不完整就丢弃整份草稿。
pub fn parse_draft(value: Option<&Value>) -> Option<Draft> {
    let value = value?;
    let rows = |key: &str| -> Vec<Row> {
        value
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_row).collect())
            .unwrap_or_default()
    };
    let mut draft = Draft {
        headers: rows("headers"),
        query: rows("query"),
        path: rows("path"),
        cookies: rows("cookies"),
        form: rows("form"),
        urlencoded: rows("urlencoded"),
        body: value
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        body_mode: parse_body_mode(
            value
                .get("bodyMode")
                .or_else(|| value.get("body_mode"))
                .and_then(Value::as_str)
                .unwrap_or("none"),
        ),
        raw_kind: parse_raw_kind(
            value
                .get("rawKind")
                .or_else(|| value.get("raw_kind"))
                .and_then(Value::as_str)
                .unwrap_or("json"),
        ),
        host: value
            .get("host")
            .and_then(Value::as_str)
            .filter(|host| !host.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(crate::http_file::default_host),
    };
    draft.normalize();
    Some(draft)
}

fn parse_row(value: &Value) -> Option<Row> {
    let key = value
        .get("key")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let ty = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("string")
        .to_string();
    Some(Row {
        key,
        value: value
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        file: value
            .get("file")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| ty.eq_ignore_ascii_case("file")),
        ty,
        required: value
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        enabled: value
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    })
}

fn parse_body_mode(name: &str) -> BodyMode {
    match name {
        "form" | "form-data" | "formData" => BodyMode::FormData,
        "urlencoded" => BodyMode::Urlencoded,
        "raw" => BodyMode::Raw,
        _ => BodyMode::None,
    }
}

fn parse_raw_kind(name: &str) -> RawKind {
    match name {
        "xml" => RawKind::Xml,
        "html" => RawKind::Html,
        "text" => RawKind::Text,
        _ => RawKind::Json,
    }
}

/// 接口详情里只放显示用字段，源码路径和行号用于“跳到源码”。
pub fn api_json(api: &Api, key: &str) -> Value {
    json!({
        "key": key,
        "name": api.name,
        "summary": if api.summary.is_empty() { api.name.clone() } else { api.summary.clone() },
        "description": api.description,
        "method": api.method,
        "path": api.path,
        "className": api.class_name,
        "package": api.package,
        "file": api.file,
        "deprecated": api.deprecated,
        "manual": api.file.is_empty(),
        "params": api.params.iter().map(|param| json!({
            "name": param.name,
            "type": param.ty,
            "kind": format!("{:?}", param.kind).to_ascii_lowercase(),
            "required": param.required,
            "description": param.description,
        })).collect::<Vec<_>>(),
    })
}

/// 请求/响应模型预览：字段表 + 递归展开后的示例 JSON。
pub fn model_json(api: &Api, classes: &HashMap<String, crate::scan::ClassInfo>) -> Value {
    let fields_json = |fields: Vec<&crate::scan::Field>| -> Vec<Value> {
        fields
            .into_iter()
            .map(|f| {
                json!({
                    "name": f.name,
                    "type": f.ty,
                    "required": f.required,
                    "description": f.doc,
                })
            })
            .collect()
    };
    let request = api
        .params
        .iter()
        .find(|p| p.kind == crate::scan::ParamKind::Body)
        .map(|body| {
            let fields = crate::scan::type_fields(&body.ty, classes);
            let (sample, _) = crate::scan::body_schema(api, classes);
            json!({
                "type": body.ty,
                "fields": fields_json(fields),
                "sample": sample,
            })
        });
    let response = if api.returns.trim().is_empty() {
        None
    } else {
        let fields = crate::scan::type_fields(&api.returns, classes);
        let sample = crate::scan::type_value(&api.returns, classes);
        Some(json!({
            "type": api.returns,
            "fields": fields_json(fields),
            "sample": sample,
            "description": api.returns_doc,
        }))
    };
    json!({ "request": request, "response": response })
}

pub fn response_json(ex: &Exchange) -> Value {
    json!({
        "status": ex.status,
        "statusText": status_text(ex.status),
        "size": ex.bytes.len(),
        "body": ex.body,
        "pretty": ex.pretty_body(),
        "headers": ex.headers.iter().map(|(name, value)| json!({
            "name": name,
            "value": value,
        })).collect::<Vec<_>>(),
    })
}

pub fn history_json(entries: &[HistoryEntry]) -> Vec<Value> {
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            json!({
                "index": index,
                "time": entry.time,
                "method": entry.method,
                "url": entry.url,
                "status": entry.status,
                "statusText": status_text(entry.status),
                "response": entry.response,
            })
        })
        .collect()
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ if status >= 200 && status < 300 => "Success",
        _ if status >= 300 && status < 400 => "Redirect",
        _ if status >= 400 && status < 500 => "Client Error",
        _ if status >= 500 => "Server Error",
        _ => "",
    }
}

/// 自动树按与原生树一致的「模块 › 包 › Controller › 接口」顺序输出扁平节点。
pub fn auto_tree(apis: &[Api], root: &str, collapsed: &HashSet<String>) -> (Vec<Value>, usize) {
    let mut grouped: BTreeMap<String, BTreeMap<String, BTreeMap<String, Vec<&Api>>>> =
        BTreeMap::new();
    for api in apis {
        let module = view::module_of(&api.file, root);
        let package = if api.package.is_empty() {
            "(默认包)".to_string()
        } else {
            api.package.clone()
        };
        grouped
            .entry(module)
            .or_default()
            .entry(package)
            .or_default()
            .entry(api.class_name.clone())
            .or_default()
            .push(api);
    }
    for packages in grouped.values_mut() {
        for classes in packages.values_mut() {
            for list in classes.values_mut() {
                list.sort_by(|a, b| a.path.cmp(&b.path).then(a.method.cmp(&b.method)));
            }
        }
    }

    let mut nodes = Vec::new();
    let mut total = 0;
    for (module, packages) in grouped {
        let module_key = view::module_key(&module);
        let module_count: usize = packages
            .values()
            .map(|classes| classes.values().map(Vec::len).sum::<usize>())
            .sum();
        total += module_count;
        nodes.push(node(
            &module_key,
            None,
            0,
            &module,
            "module",
            &format!("{module_count} 个接口"),
            !collapsed.contains(&module_key),
            None,
            None,
        ));
        for (package, classes) in packages {
            let package_key = view::package_key(&package, &module);
            let package_count: usize = classes.values().map(Vec::len).sum();
            nodes.push(node(
                &package_key,
                Some(&module_key),
                1,
                &package,
                "package",
                &format!("{package_count} 个接口"),
                !collapsed.contains(&package_key),
                None,
                None,
            ));
            for (class, list) in classes {
                let class_key = view::controller_key(list[0]);
                nodes.push(node(
                    &class_key,
                    Some(&package_key),
                    2,
                    &class,
                    "class",
                    &format!("{} 个接口", list.len()),
                    !collapsed.contains(&class_key),
                    None,
                    None,
                ));
                for api in list {
                    let label = if api.summary.is_empty() {
                        api.name.clone()
                    } else {
                        api.summary.clone()
                    };
                    let label = if api.deprecated {
                        format!("{label}（已废弃）")
                    } else {
                        label
                    };
                    let note = api.description.lines().next().unwrap_or("").trim();
                    let detail = if note.is_empty() {
                        format!("{} {}", api.method, api.path)
                    } else {
                        format!("{} {} · {note}", api.method, api.path)
                    };
                    let api_key = view::endpoint_key(api);
                    nodes.push(node(
                        &api_key,
                        Some(&class_key),
                        3,
                        &label,
                        "api",
                        &detail,
                        true,
                        Some(api),
                        Some(&api_key),
                    ));
                }
            }
        }
    }
    (nodes, total)
}

/// 手动树的 key 与原生树保持一致，原有新增/重命名/删除链路无需重写。
pub fn manual_tree(entries: &[ManualApi], collapsed: &HashSet<String>) -> (Vec<Value>, usize) {
    let total = entries.iter().filter(|entry| entry.is_api()).count();
    let mut by_parent: BTreeMap<&str, Vec<&ManualApi>> = BTreeMap::new();
    for entry in entries {
        by_parent
            .entry(entry.parent.as_str())
            .or_default()
            .push(entry);
    }
    for children in by_parent.values_mut() {
        children.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.name.cmp(&b.name)));
    }

    let mut nodes = vec![node(
        manual_view::ROOT,
        None,
        0,
        "手动 APIs",
        "root",
        &format!("{total} 个接口"),
        !collapsed.contains(manual_view::ROOT),
        None,
        None,
    )];
    let mut visited = HashSet::new();
    append_manual_children(
        "0",
        manual_view::ROOT,
        1,
        &by_parent,
        &mut visited,
        &mut nodes,
        None,
    );
    (nodes, total)
}

fn append_manual_children(
    parent_id: &str,
    parent_key: &str,
    depth: usize,
    by_parent: &BTreeMap<&str, Vec<&ManualApi>>,
    visited: &mut HashSet<String>,
    nodes: &mut Vec<Value>,
    collapsed: Option<&HashSet<String>>,
) {
    let Some(children) = by_parent.get(parent_id) else {
        return;
    };
    for entry in children {
        // 损坏数据可能形成父子环，遇到重复 id 直接跳过。
        if !visited.insert(entry.id.clone()) {
            continue;
        }
        let key = manual_view::item_key(&entry.id);
        let folder = entry.folder;
        let detail = if folder {
            let count = count_manual_apis(entry, by_parent, &mut HashSet::new());
            format!("{count} 个接口")
        } else {
            format!("{} {}", entry.method, entry.path)
        };
        let api = (!folder).then(|| entry.to_api());
        let api_key = (!folder).then(|| view::manual_endpoint_key(&entry.to_api()));
        nodes.push(node(
            &key,
            Some(parent_key),
            depth,
            &entry.name,
            if folder { "folder" } else { "api" },
            &detail,
            collapsed.is_none_or(|keys| !keys.contains(&key)),
            api.as_ref(),
            api_key.as_deref(),
        ));
        if folder {
            append_manual_children(
                &entry.id,
                &key,
                depth + 1,
                by_parent,
                visited,
                nodes,
                collapsed,
            );
        }
    }
}

fn count_manual_apis(
    entry: &ManualApi,
    by_parent: &BTreeMap<&str, Vec<&ManualApi>>,
    seen: &mut HashSet<String>,
) -> usize {
    if !seen.insert(entry.id.clone()) {
        return 0;
    }
    by_parent
        .get(entry.id.as_str())
        .map(|children| {
            children
                .iter()
                .map(|child| {
                    if child.folder {
                        count_manual_apis(child, by_parent, seen)
                    } else {
                        1
                    }
                })
                .sum()
        })
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn node(
    key: &str,
    parent: Option<&str>,
    depth: usize,
    label: &str,
    kind: &str,
    detail: &str,
    expanded: bool,
    api: Option<&Api>,
    api_key: Option<&str>,
) -> Value {
    let method = api.map(|api| api.method.clone());
    let path = api.map(|api| api.path.clone());
    let deprecated = api.is_some_and(|api| api.deprecated);
    json!({
        "key": key,
        "parent": parent,
        "depth": depth,
        "label": label,
        "kind": kind,
        "detail": detail,
        "expanded": expanded,
        "expandable": kind != "api",
        "method": method,
        "path": path,
        "apiKey": api_key,
        "deprecated": deprecated,
    })
}

/// 页面右侧环境菜单直接使用这份列表，避免再弹一次宿主选择框。
pub fn environment_json() -> (String, Vec<Value>) {
    let selected = crate::debug::selected_env_name();
    let mut items = vec![json!({
        "name": crate::debug::DEFAULT_ENV,
        "prefix": "",
    })];
    items.extend(
        crate::debug::debug_envs()
            .into_iter()
            .map(|(name, prefix)| {
                json!({
                    "name": name,
                    "prefix": prefix,
                })
            }),
    );
    (selected, items)
}
