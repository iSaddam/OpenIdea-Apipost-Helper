//! 接口文档导出：OpenAPI 3.0 与 Markdown。
//! 只依赖扫描后的 Api / ClassInfo 模型，和上传、调试共用同一份字段解析结果，
//! 避免文档里出现的参数与实际请求示例不一致。

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use crate::scan::{Api, ClassInfo, ParamKind, body_fields, body_schema, find_class};

/// 生成 OpenAPI 3.0 JSON 文本。`base_url` 作为 servers 的默认地址。
pub fn openapi_json(apis: &[Api], classes: &HashMap<String, ClassInfo>, base_url: &str) -> String {
    let mut components: BTreeMap<String, Value> = BTreeMap::new();
    let mut paths: BTreeMap<String, serde_json::Map<String, Value>> = BTreeMap::new();
    for api in apis {
        let mut operation = serde_json::Map::new();
        operation.insert("tags".into(), json!([api.class_name]));
        operation.insert(
            "summary".into(),
            json!(if api.summary.is_empty() {
                &api.name
            } else {
                &api.summary
            }),
        );
        operation.insert("operationId".into(), json!(operation_id(api)));
        if !api.description.is_empty() {
            operation.insert("description".into(), json!(api.description));
        }
        if api.deprecated {
            operation.insert("deprecated".into(), json!(true));
        }
        let mut parameters = Vec::new();
        for p in api.params.iter().filter(|p| {
            matches!(
                p.kind,
                ParamKind::Path | ParamKind::Query | ParamKind::Header | ParamKind::Cookie
            )
        }) {
            let location = match p.kind {
                ParamKind::Path => "path",
                ParamKind::Query => "query",
                ParamKind::Header => "header",
                ParamKind::Cookie => "cookie",
                _ => continue,
            };
            let mut item = json!({
                "name": p.name,
                "in": location,
                "required": if location == "path" { true } else { p.required },
                "schema": schema_for_type(&p.ty, classes, 0, &mut components, &mut HashSet::new()),
            });
            if !p.description.is_empty() {
                item["description"] = json!(p.description);
            }
            parameters.push(item);
        }
        if !parameters.is_empty() {
            operation.insert("parameters".into(), Value::Array(parameters));
        }
        if let Some(body) = api.params.iter().find(|p| p.kind == ParamKind::Body) {
            let schema =
                schema_for_type(&body.ty, classes, 0, &mut components, &mut HashSet::new());
            let content = json!({
                "application/json": { "schema": schema }
            });
            operation.insert(
                "requestBody".into(),
                json!({
                    "required": body.required,
                    "content": content,
                    "description": body.description,
                }),
            );
        } else if let Some(form) = api
            .params
            .iter()
            .find(|p| p.kind == ParamKind::Form || p.kind == ParamKind::Part)
        {
            let multipart = api.params.iter().any(|p| p.kind == ParamKind::Part);
            let fields: Vec<_> = api
                .params
                .iter()
                .filter(|p| p.kind == ParamKind::Form || p.kind == ParamKind::Part)
                .collect();
            let mut properties = serde_json::Map::new();
            let mut required = Vec::new();
            for p in fields {
                properties.insert(
                    p.name.clone(),
                    schema_for_type(&p.ty, classes, 0, &mut components, &mut HashSet::new()),
                );
                if p.required {
                    required.push(Value::String(p.name.clone()));
                }
            }
            let media = if multipart {
                "multipart/form-data"
            } else {
                "application/x-www-form-urlencoded"
            };
            let schema =
                json!({ "type": "object", "properties": properties, "required": required });
            operation.insert(
                "requestBody".into(),
                json!({
                    "required": form.required,
                    "content": { media: { "schema": schema } },
                }),
            );
        }
        let response_schema = if api.returns.trim().is_empty() || api.returns.trim() == "void" {
            json!({})
        } else {
            schema_for_type(
                &api.returns,
                classes,
                0,
                &mut components,
                &mut HashSet::new(),
            )
        };
        let mut response = json!({
            "description": if api.returns_doc.is_empty() { "OK" } else { api.returns_doc.as_str() },
        });
        if response_schema.as_object().is_some_and(|o| !o.is_empty()) {
            response["content"] = json!({ "application/json": { "schema": response_schema } });
        }
        operation.insert("responses".into(), json!({ "200": response }));
        let path_key = api.path.clone();
        paths
            .entry(path_key)
            .or_default()
            .insert(api.method.to_ascii_lowercase(), Value::Object(operation));
    }
    let paths_map: serde_json::Map<String, Value> = paths
        .into_iter()
        .map(|(path, ops)| (path, Value::Object(ops)))
        .collect();
    let mut root = json!({
        "openapi": "3.0.3",
        "info": {
            "title": "Apipost Helper API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": format!("由 Apipost Helper 从项目源码生成，共 {} 个接口。", apis.len()),
        },
        "paths": paths_map,
    });
    let base = base_url.trim().trim_end_matches('/');
    if !base.is_empty() {
        root["servers"] = json!([{ "url": base }]);
    }
    if !components.is_empty() {
        root["components"] = json!({ "schemas": components });
    }
    serde_json::to_string_pretty(&root).unwrap_or_else(|_| "{}".into())
}

/// 生成 Markdown 接口文档，按 Controller 分组、保留 Javadoc/KDoc 说明。
pub fn markdown(apis: &[Api], classes: &HashMap<String, ClassInfo>, base_url: &str) -> String {
    let mut out = String::new();
    out.push_str("# 接口文档\n\n");
    out.push_str(&format!(
        "> 由 Apipost Helper 生成，共 {} 个接口。\n\n",
        apis.len()
    ));
    let base = base_url.trim().trim_end_matches('/');
    if !base.is_empty() {
        out.push_str(&format!("**基础地址**：`{base}`\n\n"));
    }
    let mut grouped: BTreeMap<&str, Vec<&Api>> = BTreeMap::new();
    for api in apis {
        grouped
            .entry(api.class_name.as_str())
            .or_default()
            .push(api);
    }
    for (class_name, list) in grouped {
        out.push_str(&format!("## {class_name}\n\n"));
        for api in list {
            let title = if api.summary.is_empty() {
                &api.name
            } else {
                &api.summary
            };
            out.push_str(&format!(
                "### `{} {}` · {}\n\n",
                api.method, api.path, title
            ));
            if api.deprecated {
                out.push_str("> **已废弃**\n\n");
            }
            if !api.description.is_empty() {
                out.push_str(&format!("{}\n\n", api.description));
            }
            let params: Vec<_> = api
                .params
                .iter()
                .filter(|p| p.kind != ParamKind::Body)
                .collect();
            if !params.is_empty() {
                out.push_str(
                    "| 位置 | 参数名 | 类型 | 必填 | 说明 |\n| --- | --- | --- | --- | --- |\n",
                );
                for p in params {
                    let location = match p.kind {
                        ParamKind::Path => "path",
                        ParamKind::Query => "query",
                        ParamKind::Header => "header",
                        ParamKind::Cookie => "cookie",
                        ParamKind::Form => "form",
                        ParamKind::Part => "file",
                        ParamKind::Body => "body",
                    };
                    let description = p.description.replace('|', "\\|").replace('\n', " ");
                    out.push_str(&format!(
                        "| {} | `{}` | `{}` | {} | {} |\n",
                        location,
                        p.name,
                        escape_inline(&p.ty),
                        if p.required { "是" } else { "否" },
                        description
                    ));
                }
                out.push('\n');
            }
            if api.params.iter().any(|p| p.kind == ParamKind::Body) {
                out.push_str("**请求体示例**：\n\n```json\n");
                let (value, _) = body_schema(api, classes);
                out.push_str(&serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into()));
                out.push_str("\n```\n\n");
                let fields = body_fields(api, classes);
                if !fields.is_empty() {
                    out.push_str("| 字段 | 类型 | 必填 | 说明 |\n| --- | --- | --- | --- |\n");
                    for field in fields {
                        let description = field.doc.replace('|', "\\|").replace('\n', " ");
                        out.push_str(&format!(
                            "| `{}` | `{}` | {} | {} |\n",
                            field.name,
                            escape_inline(&field.ty),
                            if field.required { "是" } else { "否" },
                            description
                        ));
                    }
                    out.push('\n');
                }
            }
            if !api.returns.trim().is_empty() {
                let extra = if api.returns_doc.is_empty() {
                    String::new()
                } else {
                    format!("（{}）", api.returns_doc)
                };
                out.push_str(&format!(
                    "**响应类型**：`{}`{}\n\n",
                    escape_inline(&api.returns),
                    extra
                ));
            }
        }
    }
    out
}

fn operation_id(api: &Api) -> String {
    let sanitized: String = api
        .path
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    format!(
        "{}_{}_{}",
        api.class_name,
        api.name,
        sanitized.trim_matches('_')
    )
}

fn escape_inline(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// 把 Java/Kotlin 类型转换成 JSON Schema，并在遇到 DTO 时顺手登记组件。
fn schema_for_type(
    ty: &str,
    classes: &HashMap<String, ClassInfo>,
    depth: usize,
    components: &mut BTreeMap<String, Value>,
    visiting: &mut HashSet<String>,
) -> Value {
    let t = ty.trim().trim_end_matches('?').trim();
    if t.is_empty() || depth >= 5 {
        return json!({});
    }
    let lower = t.to_ascii_lowercase();
    if lower.contains("list")
        || lower.contains("set")
        || lower.contains("array")
        || lower.ends_with("[]")
    {
        let inner = t
            .split('<')
            .nth(1)
            .and_then(|s| s.split('>').next())
            .unwrap_or_else(|| t.trim_end_matches("[]"));
        let inner = inner
            .trim()
            .trim_start_matches("out ")
            .trim_start_matches("in ");
        return json!({
            "type": "array",
            "items": schema_for_type(inner, classes, depth + 1, components, visiting),
        });
    }
    if lower.starts_with("map") || lower.contains("map<") {
        return json!({ "type": "object" });
    }
    // 响应里的 Result<T> / ResponseEntity<T> 等包装类型取真实载荷类型展开
    if let Some(inner) = unwrap_generic_wrapper(t) {
        return schema_for_type(inner, classes, depth + 1, components, visiting);
    }
    if lower.contains("string") || lower.contains("char") {
        return json!({ "type": "string" });
    }
    if lower.contains("bool") {
        return json!({ "type": "boolean" });
    }
    if lower.contains("bigdecimal")
        || lower.contains("double")
        || lower.contains("float")
        || lower.contains("number")
    {
        return json!({ "type": "number" });
    }
    if lower.contains("int")
        || lower.contains("long")
        || lower.contains("short")
        || lower.contains("byte")
        || lower == "long?"
    {
        return json!({ "type": "integer" });
    }
    if lower.contains("date") || lower.contains("time") || lower.contains("instant") {
        return json!({ "type": "string", "format": "date-time" });
    }
    let Some(info) = find_class(classes, t) else {
        return json!({ "type": "string" });
    };
    let key = info
        .name
        .rsplit('.')
        .next()
        .unwrap_or(&info.name)
        .replace('$', ".");
    if visiting.contains(&key) {
        return json!({ "$ref": format!("#/components/schemas/{key}") });
    }
    if !components.contains_key(&key) {
        visiting.insert(key.clone());
        let schema = object_schema(info, classes, depth, components, visiting);
        components.insert(key.clone(), schema);
        visiting.remove(&key);
    }
    json!({ "$ref": format!("#/components/schemas/{key}") })
}

fn unwrap_generic_wrapper(ty: &str) -> Option<&str> {
    let start = ty.find('<')?;
    let outer = ty[..start].trim().rsplit('.').next().unwrap_or("");
    if !matches!(
        outer,
        "Result"
            | "ResponseEntity"
            | "Optional"
            | "Page"
            | "Mono"
            | "Flux"
            | "ApiResponse"
            | "CommonResult"
            | "R"
    ) {
        return None;
    }
    let rest = &ty[start + 1..];
    let mut depth = 0i32;
    let mut end = rest.len();
    for (idx, ch) in rest.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' if depth == 0 => {
                end = idx;
                break;
            }
            '>' => depth -= 1,
            ',' if depth == 0 => {
                end = idx;
                break;
            }
            _ => {}
        }
    }
    let inner = rest[..end].trim().trim_end_matches('?');
    (!inner.is_empty() && inner != ty).then_some(inner)
}

fn object_schema(
    info: &ClassInfo,
    classes: &HashMap<String, ClassInfo>,
    depth: usize,
    components: &mut BTreeMap<String, Value>,
    visiting: &mut HashSet<String>,
) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    let mut seen = HashSet::new();
    let mut cur = Some(info);
    let with_parent = crate::scan::include_parent_field();
    while let Some(c) = cur {
        if !seen.insert(c.name.as_str()) {
            break;
        }
        for field in &c.fields {
            if !field.is_data() || field.deprecated || properties.contains_key(&field.name) {
                continue;
            }
            let mut schema = schema_for_type(&field.ty, classes, depth + 1, components, visiting);
            if !field.doc.is_empty() {
                if let Some(obj) = schema.as_object_mut() {
                    if !obj.contains_key("$ref") {
                        obj.insert("description".into(), json!(field.doc));
                    }
                }
            }
            properties.insert(field.name.clone(), schema);
            if field.required {
                required.push(Value::String(field.name.clone()));
            }
        }
        if !with_parent {
            break;
        }
        cur = c.parent.as_ref().and_then(|p| find_class(classes, p));
    }
    let mut schema = json!({ "type": "object", "properties": properties });
    if !required.is_empty() {
        schema["required"] = Value::Array(required);
    }
    if !info.doc.is_empty() {
        schema["description"] = json!(info.doc);
    }
    schema
}
