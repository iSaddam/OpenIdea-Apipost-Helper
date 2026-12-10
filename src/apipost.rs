//! Apipost 云端协议：只实现插件用得到的三个接口（团队/项目树、上传接口）。
//! 之所以直接拼 JSON 而不是定义结构体，是因为字段大多可省略，
//! 服务端按“有值才处理”的逻辑解析，用 Value 更好控制哪些字段真的发出去。

use std::collections::HashMap;

use openidea_plugin::{Error, HttpRequest, host};
use serde_json::{Map, Value, json};

use crate::scan::{Api, ClassInfo, Param, ParamKind, body_fields};

pub const DEFAULT_SERVER: &str = "https://open.apipost.net";
const TOKEN_SECRET: &str = "apipost-token";

/// 服务地址，去掉末尾斜杠，避免拼出双斜杠。
pub fn server_url() -> String {
    let raw = host::setting_string("serverUrl").unwrap_or_default();
    let raw = if raw.trim().is_empty() { DEFAULT_SERVER.to_string() } else { raw.trim().to_string() };
    raw.trim_end_matches('/').to_string()
}

pub fn has_token() -> bool {
    host::secret_is_set(TOKEN_SECRET)
}

/// 统一请求头。Token 用占位符交给宿主填充，插件本身永远读不到明文。
fn headers() -> Vec<(String, String)> {
    let lang = host::setting_string("language").unwrap_or_else(|| "zh-cn".into());
    vec![
        ("Apipost-Token".into(), format!("{{{{secret:{TOKEN_SECRET}}}}}")),
        ("Apipost-Language".into(), lang),
        ("Apipost-Terminal".into(), "idea".into()),
        ("Apipost-Version".into(), "1.1.0".into()),
        ("Content-Type".into(), "application/json".into()),
    ]
}

/// 发请求并把 `{code,msg,data}` 拆开；code 非 0 一律当失败，11000 单独提示 Token。
fn call(method: &str, path: &str, body: Option<Value>) -> Result<Value, Error> {
    let req = HttpRequest {
        method: method.into(),
        url: format!("{}{}", server_url(), path),
        headers: headers(),
        body: body.map(|b| b.to_string().into_bytes()),
        timeout_ms: Some(20_000),
    };
    let res = host::fetch(&req)?;
    let text = res.text();
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| Error::Failed(format!("Apipost 返回了非 JSON 内容（HTTP {}）：{}", res.status, clip(&text))))?;
    match v.get("code").and_then(Value::as_i64) {
        Some(0) => Ok(v.get("data").cloned().unwrap_or(Value::Null)),
        Some(11000) => Err(Error::Failed("Token 无效或已过期，请重新执行「Apipost: 设置 Token」。".into())),
        // 10003：同一个 target_id 已经在云端存在
        Some(10003) => Err(Error::Failed("这个接口已经上传过了，请先在 Apipost 网页端删除再传。".into())),
        _ => {
            let msg = v.get("msg").and_then(Value::as_str).unwrap_or("未知错误");
            Err(Error::Failed(format!("Apipost 返回错误：{msg}")))
        }
    }
}

fn clip(text: &str) -> String {
    let mut out: String = text.chars().take(200).collect();
    if text.chars().count() > 200 {
        out.push('…');
    }
    out
}

/// 一个可选的项目：团队名 / 项目名 / 两个 id。
#[derive(Clone, Debug)]
pub struct Project {
    pub team_name: String,
    pub team_id: String,
    pub name: String,
    pub id: String,
}

impl Project {
    /// 选择框里显示的一行。
    pub fn label(&self) -> String {
        format!("{} / {}", self.team_name, self.name)
    }
}

/// 取字段，兼容两种命名：线上接口返回的是 `team_id` / `project_id`，
/// 而官方 IDEA 插件的实体用的是 `teamId` / `projectId`，两边都要认。
fn field<'a>(v: &'a Value, camel: &str, snake: &str) -> Option<&'a str> {
    v.get(camel).or_else(|| v.get(snake)).and_then(Value::as_str)
}

/// 拉取团队和项目树，摊平成可选列表。
pub fn projects() -> Result<Vec<Project>, Error> {
    let data = call("GET", "/plugin/project/v1/tp_tree_list", None)?;
    let mut out = Vec::new();
    let Some(teams) = data.as_array() else { return Ok(out) };
    for team in teams {
        let team_name = team.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let team_id = field(team, "teamId", "team_id").unwrap_or("").to_string();
        let Some(list) = team.get("project").and_then(Value::as_array) else { continue };
        for p in list {
            let name = p.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let id = field(p, "projectId", "project_id").unwrap_or("").to_string();
            if !id.is_empty() {
                out.push(Project { team_name: team_name.clone(), team_id: team_id.clone(), name, id });
            }
        }
    }
    Ok(out)
}

/// 生成一个稳定的数字 id：服务端只接受数字型的 id（字符串会解析失败），
/// 而 Apipost 只要求同一接口内唯一，所以用内容哈希既唯一又可重复。
fn param_id(seed: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    // 压在 15 位以内：服务端按 long 解析 id，超过 16 位会被当成占位符文本，
    // 整个请求直接解析失败。同一接口内唯一即可，哈希截断足够。
    h % 900_000_000_000_000 + 100_000_000
}

fn param_value(p: &Param) -> String {
    // 给个能直接跑通的示例值，比空串更接近 IDEA 插件的默认行为
    let ty = p.ty.to_ascii_lowercase();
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

fn param_json(seed: &str, p: &Param) -> Value {
    json!({
        "param_id": param_id(&format!("{seed}/{}", p.name)),
        "key": p.name,
        "value": param_value(p),
        "content_type": "text",
        "file_name": "",
        "description": p.description,
        "is_checked": 1,
        "not_null": if p.required { 1 } else { 0 },
        "field_type": "string",
    })
}

/// 把 DTO 字段拼成示例 JSON；只处理一层，泛型/继承留到后续版本。
fn body_sample(api: &Api, classes: &HashMap<String, ClassInfo>) -> (String, Vec<Value>) {
    let fields = body_fields(api, classes);
    if fields.is_empty() {
        return ("{}".into(), Vec::new());
    }
    let mut obj = Map::new();
    let mut params = Vec::new();
    for f in fields {
        let v = json_value_for(&f.ty);
        obj.insert(f.name.clone(), v);
        params.push(json!({
            "param_id": param_id(&format!("{}/{}/{}", api.method, api.path, f.name)),
            "key": f.name,
            "value": "",
            "content_type": "text",
            "file_name": "",
            "description": f.doc,
            "is_checked": 1,
            "not_null": 0,
            "field_type": f.ty,
        }));
    }
    (Value::Object(obj).to_string(), params)
}

fn json_value_for(ty: &str) -> Value {
    let t = ty.to_ascii_lowercase();
    if t.contains("string") || t.contains("char") {
        Value::String(String::new())
    } else if t.contains("bool") {
        Value::Bool(false)
    } else if t.contains("list") || t.contains("set") || t.contains("[]") {
        Value::Array(Vec::new())
    } else if t.contains("int") || t.contains("long") || t.contains("short") || t.contains("bigdecimal") || t.contains("double") || t.contains("float") {
        Value::Number(0.into())
    } else {
        Value::Null
    }
}

/// 把一个接口变成 Apipost 的 V8Api。
fn api_json(
    api: &Api,
    project_id: &str,
    parent_id: &str,
    target_id: u64,
    sort: usize,
    classes: &HashMap<String, ClassInfo>,
) -> Value {
    let seed = format!("{} {}", api.method, api.path);
    let pick = |kind: ParamKind| -> Vec<Value> {
        api.params.iter().filter(|p| p.kind == kind).map(|p| param_json(&seed, p)).collect()
    };
    let query = pick(ParamKind::Query);
    let restful = pick(ParamKind::Path);
    let header = pick(ParamKind::Header);
    let cookie = pick(ParamKind::Cookie);
    let form = pick(ParamKind::Form);

    let mut body = json!({ "mode": "none", "raw": "", "raw_parameter": [], "raw_schema": {} });
    if !form.is_empty() {
        body = json!({ "mode": "urlencoded", "parameter": form, "raw": "", "raw_parameter": [], "raw_schema": {} });
    } else if api.params.iter().any(|p| p.kind == ParamKind::Body) {
        let (raw, raw_params) = body_sample(api, classes);
        body = json!({ "mode": "raw", "raw": raw, "raw_parameter": raw_params, "raw_schema": {} });
    }

    let mut request = Map::new();
    request.insert("auth".into(), json!({ "type": "inherit" }));
    request.insert("pre_tasks".into(), json!([]));
    request.insert("post_tasks".into(), json!([]));
    request.insert("body".into(), body);
    request.insert("query".into(), json!({ "query_add_equal": 1, "parameter": query }));
    request.insert("restful".into(), json!({ "parameter": restful }));
    request.insert("header".into(), json!({ "parameter": header }));
    request.insert("cookie".into(), json!({ "parameter": cookie }));

    json!({
        "project_id": project_id,
        "target_type": "api",
        "target_id": target_id,
        "parent_id": parent_id,
        "name": api.display_name(),
        "description": api.description,
        "version": 0,
        "method": api.method,
        "url": api.path,
        "protocol": "http/1.1",
        "sort": sort,
        "mark_id": "1",
        "request": Value::Object(request),
        "response": { "example": [], "is_check_result": 0 },
    })
}

/// 接口的 target_id：由方法+路径的内容哈希得到的数字，服务端只认数字。
/// 同一个接口重复上传时 id 不变，服务端据此判定「已存在」。
fn target_id(api: &Api) -> u64 {
    param_id(&format!("{} {}", api.method, api.path))
}

/// 拉取云端已有的接口 id，用来跳过已经传过的，避免整批被 10003 挡下。
/// 云端返回的 id 写法不统一：老接口是十六进制字符串，新上传的是十进制数字，
/// 所以两种解释都收集，命中任一即视为已存在。
fn existing_target_ids(project_id: &str) -> Result<Vec<u64>, Error> {
    let data = call("GET", &format!("/plugin/api/v1/list?project_id={project_id}"), None)?;
    let Some(list) = data.get("list").and_then(Value::as_array) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for item in list {
        let Some(v) = item.get("target_id") else { continue };
        if let Some(n) = v.as_u64() {
            out.push(n);
            continue;
        }
        let Some(s) = v.as_str() else { continue };
        if let Ok(n) = s.parse::<u64>() {
            out.push(n);
        }
        if let Ok(n) = u64::from_str_radix(s, 16) {
            out.push(n);
        }
    }
    Ok(out)
}

/// 上传一批接口。`parent_id` 为 "0" 时服务端放到项目根目录。
pub fn upload(apis: &[Api], project_id: &str, parent_id: &str, classes: &HashMap<String, ClassInfo>) -> Result<String, Error> {
    if apis.is_empty() {
        return Err(Error::Invalid("没有可上传的接口".into()));
    }
    // 云端已有的先跳过：重复上传同一个 target_id 会返回 10003 整批失败，
    // 那样用户改一个接口就传不上去。
    let existing = existing_target_ids(project_id).unwrap_or_default();
    let fresh: Vec<&Api> = apis
        .iter()
        .filter(|a| !existing.contains(&target_id(a)))
        .collect();
    if fresh.is_empty() {
        return Ok(format!("{} 个接口都已存在于云端，没有新增", apis.len()));
    }
    let list: Vec<Value> = apis
        .iter()
        .filter(|a| !existing.contains(&target_id(a)))
        .enumerate()
        .map(|(i, a)| api_json(a, project_id, parent_id, target_id(a), i, classes))
        .collect();
    let body = json!({ "apis": list, "response_strategy": 1 });
    let data = call("POST", "/plugin/idea/v1/api_upload", Some(body))?;
    // 服务端有的版本只回 msg，不保证有结构化的 data
    if let Some(msg) = data.get("msg").and_then(Value::as_str) {
        return Ok(msg.to_string());
    }
    let skipped = apis.len() - fresh.len();
    if skipped > 0 {
        Ok(format!("已上传 {} 个接口，{} 个已存在并跳过", fresh.len(), skipped))
    } else {
        Ok(format!("已上传 {} 个接口", fresh.len()))
    }
}
