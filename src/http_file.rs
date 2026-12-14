//! 生成内置 HTTP Client 能直接运行的 `.http` 文本。
//! 第一版只做“看得懂、改一改就能发”的程度：路径变量给出示例值，
//! 请求体用 DTO 字段拼一个空壳 JSON，复杂类型留给用户自己填。

use std::collections::HashMap;

use openidea_plugin::host;

use crate::scan::{Api, ClassInfo, ParamKind, body_fields};

/// 调试用的服务地址，默认本地 8080。
pub fn default_host() -> String {
    let v = host::setting_string("defaultHost").unwrap_or_default();
    if v.trim().is_empty() { "http://localhost:8080".into() } else { v.trim().trim_end_matches('/').to_string() }
}

/// 设置里配置的全局 Header，一行一个 `Name: value`。
pub fn global_header_lines() -> Vec<String> {
    let raw = host::setting_string("globalHeaders").unwrap_or_default();
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && l.contains(':'))
        .map(str::to_string)
        .collect()
}

/// 路径里的 `{id}` 换成 `{{id}}`，并收集变量声明。
fn path_and_vars(api: &Api) -> (String, Vec<String>) {
    let mut path = String::new();
    let mut vars = Vec::new();
    let mut rest = api.path.as_str();
    while let Some(start) = rest.find('{') {
        let Some(end_rel) = rest[start..].find('}') else { break };
        let end = start + end_rel;
        let name = &rest[start + 1..end];
        path.push_str(&rest[..start]);
        path.push_str(&format!("{{{{{name}}}}}"));
        // 变量值优先取参数上的示例值
        let value = api
            .params
            .iter()
            .find(|p| p.kind == ParamKind::Path && p.name == name)
            .map(sample_value)
            .unwrap_or_else(|| "1".into());
        vars.push(format!("@{name} = {value}"));
        rest = &rest[end + 1..];
    }
    path.push_str(rest);
    (path, vars)
}

fn sample_value(p: &crate::scan::Param) -> String {
    let t = p.ty.to_ascii_lowercase();
    if t.contains("string") || t.contains("char") {
        "value".into()
    } else if t.contains("bool") {
        "true".into()
    } else if t.contains("double") || t.contains("float") {
        "0.0".into()
    } else {
        "1".into()
    }
}

/// 请求体示例：只展开一层 DTO 字段，没有 DTO 就留空对象。
fn body_sample(api: &Api, classes: &HashMap<String, ClassInfo>) -> Option<String> {
    let body = api.params.iter().find(|p| p.kind == ParamKind::Body)?;
    // String 请求体是原文，套一层 JSON 对象反而不对
    if body.ty.contains("String") {
        return None;
    }
    let fields = body_fields(api, classes);
    if fields.is_empty() {
        return Some("{\n  \n}".into());
    }
    let mut lines = Vec::new();
    for f in fields {
        let t = f.ty.to_ascii_lowercase();
        let v = if t.contains("string") || t.contains("char") {
            "\"\"".to_string()
        } else if t.contains("bool") {
            "false".into()
        } else if t.contains("list") || t.contains("set") {
            "[]".into()
        } else if t.contains("int") || t.contains("long") || t.contains("short") || t.contains("bigdecimal") || t.contains("double") || t.contains("float") {
            "0".into()
        } else {
            "null".into()
        };
        lines.push(format!("  \"{}\": {}", f.name, v));
    }
    Some(format!("{{\n{}\n}}", lines.join(",\n")))
}

/// 单个接口的请求块。
pub fn render_one(api: &Api, classes: &HashMap<String, ClassInfo>, host_url: &str) -> String {
    let (path, vars) = path_and_vars(api);
    // Query 参数直接拼到 URL 上，比让用户自己补更省事
    let query: Vec<String> = api
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::Query)
        .map(|p| format!("{}={}", p.name, url_encode(&sample_value(p))))
        .collect();
    let url = if query.is_empty() {
        format!("{host_url}{path}")
    } else {
        format!("{host_url}{path}?{}", query.join("&"))
    };

    let mut out = String::new();
    for v in vars {
        out.push_str(&v);
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&format!("### {} {}\n", api.method, api.path));
    if !api.description.is_empty() {
        for line in api.description.lines() {
            out.push_str(&format!("# {line}\n"));
        }
    }
    // 参数说明直接写成注释，省得用户回头翻源码确认每个字段的含义。
    let mut params: Vec<&crate::scan::Param> = api.params.iter().collect();
    params.sort_by_key(|p| p.order);
    for p in params {
        if p.description.is_empty() || p.description == p.ty {
            continue;
        }
        out.push_str(&format!("# {}：{}\n", p.name, p.description));
    }
    if !api.returns.is_empty() && api.returns != "void" {
        out.push_str(&format!("# 返回：{}\n", api.returns));
    }
    if !api.returns_doc.is_empty() {
        out.push_str(&format!("# 返回说明：{}\n", api.returns_doc));
    }
    out.push_str(&format!("{} {}\n", api.method, url));

    let headers = global_header_lines();
    let has_part = api.params.iter().any(|p| p.kind == crate::scan::ParamKind::Part);
    if has_part {
        // 文件接口的请求体由具体文件拼出来，这里只标注类型，避免生成假的 JSON。
        out.push_str("Content-Type: multipart/form-data\n");
    } else if api.params.iter().any(|p| p.kind == ParamKind::Body) {
        out.push_str("Content-Type: application/json\n");
    }
    for h in headers {
        out.push_str(&h);
        out.push('\n');
    }

    if let Some(body) = body_sample(api, classes).filter(|_| !has_part) {
        out.push('\n');
        out.push_str(&body);
        out.push('\n');
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 一批接口合成一个文件，接口之间用 `###` 分隔。
pub fn render_many(apis: &[Api], classes: &HashMap<String, ClassInfo>, host_url: &str) -> String {
    let mut out = format!("@host = {host_url}\n\n");
    for api in apis {
        out.push_str(&render_one(api, classes, "{{host}}"));
        out.push('\n');
    }
    out
}

