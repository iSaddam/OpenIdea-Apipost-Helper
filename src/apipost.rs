//! Apipost 云端协议：只实现插件用得到的三个接口（团队/项目树、上传接口）。
//! 之所以直接拼 JSON 而不是定义结构体，是因为字段大多可省略，
//! 服务端按“有值才处理”的逻辑解析，用 Value 更好控制哪些字段真的发出去。

use std::collections::HashMap;

use openidea_plugin::{Error, HttpRequest, host};
use serde_json::{Map, Value, json};

use crate::scan::{Api, ClassInfo, Param, ParamKind, body_schema};

pub const DEFAULT_SERVER: &str = "https://open.apipost.net";
const TOKEN_SECRET: &str = "apipost-token";

/// 服务地址，去掉末尾斜杠，避免拼出双斜杠。
pub fn server_url() -> String {
    let raw = host::setting_string("serverUrl").unwrap_or_default();
    let raw = if raw.trim().is_empty() {
        DEFAULT_SERVER.to_string()
    } else {
        raw.trim().to_string()
    };
    raw.trim_end_matches('/').to_string()
}

pub fn has_token() -> bool {
    host::secret_is_set(TOKEN_SECRET)
}

/// 统一请求头。Token 用占位符交给宿主填充，插件本身永远读不到明文。
fn headers() -> Vec<(String, String)> {
    let lang = host::setting_string("language").unwrap_or_else(|| "zh-cn".into());
    vec![
        (
            "Apipost-Token".into(),
            format!("{{{{secret:{TOKEN_SECRET}}}}}"),
        ),
        ("Apipost-Language".into(), lang),
        ("Apipost-Terminal".into(), "idea".into()),
        ("Apipost-Version".into(), "1.1.0".into()),
        ("Content-Type".into(), "application/json".into()),
    ]
}

/// 只带语言和终端标识的请求头；登录接口还没有 Token，不能带占位符。
fn headers_without_token() -> Vec<(String, String)> {
    let lang = host::setting_string("language").unwrap_or_else(|| "zh-cn".into());
    vec![
        ("Apipost-Language".into(), lang),
        ("Apipost-Terminal".into(), "idea".into()),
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
    let v: Value = serde_json::from_str(&text).map_err(|_| {
        Error::Failed(format!(
            "Apipost 返回了非 JSON 内容（HTTP {}）：{}",
            res.status,
            clip(&text)
        ))
    })?;
    match v.get("code").and_then(Value::as_i64) {
        Some(0) => Ok(v.get("data").cloned().unwrap_or(Value::Null)),
        Some(11000) => Err(Error::Failed(
            "Token 无效或已过期，请重新执行「Apipost: 设置 Token」。".into(),
        )),
        // 10003：同一个 target_id 或同名接口已经在云端存在
        Some(10003) => {
            let msg = v
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("云端已存在同名接口");
            Err(Error::Failed(format!(
                "{msg}（10003），请先在 Apipost 网页端删除再传。"
            )))
        }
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

/// 账号密码登录：官方插件把密码做 md5 后提交，服务端不保存明文。
/// 成功后返回 Token，由调用方写进系统钥匙串。
pub fn email_login(email: &str, password: &str) -> Result<String, Error> {
    let body = json!({
        "email": email,
        "password": format!("{:x}", md5::compute(password.as_bytes())),
    });
    let req = HttpRequest {
        method: "POST".into(),
        url: format!("{}{}", server_url(), "/plugin/login/v1/idea/email_login"),
        headers: headers_without_token(),
        body: Some(body.to_string().into_bytes()),
        timeout_ms: Some(20_000),
    };
    let res = host::fetch(&req)?;
    let text = res.text();
    let v: Value = serde_json::from_str(&text).map_err(|_| {
        Error::Failed(format!(
            "Apipost 返回了非 JSON 内容（HTTP {}）：{}",
            res.status,
            clip(&text)
        ))
    })?;
    if v.get("code").and_then(Value::as_i64) != Some(0) {
        let msg = v.get("msg").and_then(Value::as_str).unwrap_or("未知错误");
        return Err(Error::Failed(format!("登录失败：{msg}")));
    }
    let data = v.get("data").cloned().unwrap_or(Value::Null);
    // 服务端可能直接返回 Token 字符串，也可能返回带 token 字段的对象，两种都认。
    if let Some(token) = data.as_str() {
        return Ok(token.to_string());
    }
    for key in ["token", "api_token", "apipost_token"] {
        if let Some(token) = data.get(key).and_then(Value::as_str) {
            return Ok(token.to_string());
        }
    }
    Err(Error::Failed(
        "登录成功但没有返回 Token，请改用「Apipost: 设置 Token」。".into(),
    ))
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
    v.get(camel)
        .or_else(|| v.get(snake))
        .and_then(Value::as_str)
}

/// 拉取团队和项目树，摊平成可选列表。
pub fn projects() -> Result<Vec<Project>, Error> {
    let data = call("GET", "/plugin/project/v1/tp_tree_list", None)?;
    let mut out = Vec::new();
    let Some(teams) = data.as_array() else {
        return Ok(out);
    };
    for team in teams {
        let team_name = team
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let team_id = field(team, "teamId", "team_id").unwrap_or("").to_string();
        let Some(list) = team.get("project").and_then(Value::as_array) else {
            continue;
        };
        for p in list {
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let id = field(p, "projectId", "project_id")
                .unwrap_or("")
                .to_string();
            if !id.is_empty() {
                out.push(Project {
                    team_name: team_name.clone(),
                    team_id: team_id.clone(),
                    name,
                    id,
                });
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

/// 目录 id：服务端同样只接受数字，用路径内容哈希生成，稳定且唯一。
pub fn folder_id(path: &str) -> String {
    param_id(path).to_string()
}

fn param_value(p: &Param) -> String {
    // 给个能直接跑通的示例值，比空串更接近 IDEA 插件的默认行为
    let ty = p.ty.to_ascii_lowercase();
    if ty.contains("int")
        || ty.contains("long")
        || ty.contains("short")
        || ty.contains("bigdecimal")
    {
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

fn param_json(seed: &str, p: &Param, rule: crate::naming::Rule) -> Value {
    let key = param_key(&p.name, rule);
    json!({
        "param_id": param_id(&format!("{seed}/{}", key)),
        "key": key,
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
fn body_sample(
    api: &Api,
    classes: &HashMap<String, ClassInfo>,
    rule: crate::naming::Rule,
) -> (String, Vec<Value>) {
    let (value, fields) = body_schema(api, classes);
    if fields.is_empty() {
        return (value.to_string(), Vec::new());
    }
    let filters = filtered_params();
    let mut params = Vec::new();
    for (name, f) in fields {
        // 参数过滤同样作用于请求体字段。
        if filters.iter().any(|x| x == &name) {
            continue;
        }
        let key = param_key(&name, rule);
        params.push(json!({
            "param_id": param_id(&format!("{}/{}/{}", api.method, api.path, key)),
            "key": key,
            "value": "",
            "content_type": "text",
            "file_name": "",
            "description": f.doc,
            "is_checked": 1,
            "not_null": if f.required { 1 } else { 0 },
            "field_type": f.ty,
        }));
    }
    (value.to_string(), params)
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
    let rule = naming_rule();
    let seed = format!("{} {}", api.method, api.path);
    let filters = filtered_params();
    let pick = |kind: ParamKind| -> Vec<Value> {
        let mut list: Vec<&Param> = api
            .params
            .iter()
            .filter(|p| p.kind == kind)
            // 参数过滤：命中名单的参数不上传。
            .filter(|p| !filters.iter().any(|f| f == &p.name))
            .collect();
        // 参数顺序跟源码签名保持一致，Apipost 里编辑时更直观
        list.sort_by_key(|p| p.order);
        list.into_iter()
            .map(|p| param_json(&seed, p, rule))
            .collect()
    };
    let mut query = pick(ParamKind::Query);
    let mut restful = pick(ParamKind::Path);
    let mut header = pick(ParamKind::Header);
    let mut cookie = pick(ParamKind::Cookie);
    let form = pick(ParamKind::Form);
    // 文件参数和普通表单字段混在一起，但要用 multipart 模式。
    let parts: Vec<Value> = api
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::Part)
        .map(|p| {
            let key = param_key(&p.name, rule);
            json!({
                "param_id": param_id(&format!("{seed}/{key}")),
                "key": key,
                "value": "",
                "content_type": "file",
                "file_name": p.name,
                "description": p.description,
                "is_checked": 1,
                "not_null": if p.required { 1 } else { 0 },
                "field_type": "file",
            })
        })
        .collect();

    let body = if let Some(draft) = &api.manual_draft {
        let rows_for = |kind: crate::debug::RowKind| -> Vec<Value> {
            draft
                .rows(kind)
                .iter()
                .filter(|row| {
                    !row.key.trim().is_empty() && !filters.iter().any(|name| name == &row.key)
                })
                .map(|row| {
                    let key = param_key(&row.key, rule);
                    json!({
                        "param_id": param_id(&format!("{seed}/{key}")),
                        "key": key,
                        "value": if row.file { "" } else { &row.value },
                        "content_type": if row.file { "file" } else { "text" },
                        "file_name": if row.file { &row.key } else { "" },
                        "description": row.description,
                        "is_checked": 1,
                        "not_null": if row.required { 1 } else { 0 },
                        "field_type": if row.file { "file" } else { row.ty.as_str() },
                    })
                })
                .collect()
        };
        query = rows_for(crate::debug::RowKind::Query);
        restful = rows_for(crate::debug::RowKind::Path);
        header = rows_for(crate::debug::RowKind::Header);
        cookie = rows_for(crate::debug::RowKind::Cookie);
        match draft.body_mode {
            crate::debug::BodyMode::None => {
                json!({ "mode": "none", "raw": "", "raw_parameter": [], "raw_schema": {} })
            }
            crate::debug::BodyMode::FormData => {
                json!({ "mode": "multipart", "parameter": rows_for(crate::debug::RowKind::FormData), "raw": "", "raw_parameter": [], "raw_schema": {} })
            }
            crate::debug::BodyMode::Urlencoded => {
                json!({ "mode": "urlencoded", "parameter": rows_for(crate::debug::RowKind::Urlencoded), "raw": "", "raw_parameter": [], "raw_schema": {} })
            }
            crate::debug::BodyMode::Raw => {
                json!({ "mode": draft.raw_kind.name(), "raw": draft.body, "raw_parameter": [], "raw_schema": {} })
            }
        }
    } else if !parts.is_empty() {
        let mut parameter = form.clone();
        parameter.extend(parts);
        json!({ "mode": "multipart", "parameter": parameter, "raw": "", "raw_parameter": [], "raw_schema": {} })
    } else if !form.is_empty() {
        json!({ "mode": "urlencoded", "parameter": form, "raw": "", "raw_parameter": [], "raw_schema": {} })
    } else if api.params.iter().any(|p| p.kind == ParamKind::Body) {
        let (raw, raw_params) = body_sample(api, classes, rule);
        json!({ "mode": "raw", "raw": raw, "raw_parameter": raw_params, "raw_schema": {} })
    } else {
        json!({ "mode": "none", "raw": "", "raw_parameter": [], "raw_schema": {} })
    };

    let mut request = Map::new();
    request.insert("auth".into(), json!({ "type": "inherit" }));
    request.insert("pre_tasks".into(), json!([]));
    request.insert("post_tasks".into(), json!([]));
    request.insert("body".into(), body);
    request.insert(
        "query".into(),
        json!({ "query_add_equal": 1, "parameter": query }),
    );
    request.insert("restful".into(), json!({ "parameter": restful }));
    request.insert("header".into(), json!({ "parameter": header }));
    request.insert("cookie".into(), json!({ "parameter": cookie }));

    // 废弃接口仍允许上传，但用 mark_id 标记，便于在云端筛出来。
    let mark_id = if api.deprecated { "2" } else { "1" };
    // Host 前缀只影响上传后的完整地址，路径本身保持项目里的写法
    let prefix = host::setting_string("hostPrefix").unwrap_or_default();
    let prefix = prefix.trim().trim_end_matches('/');
    let url = if prefix.is_empty() {
        api.path.clone()
    } else {
        format!("{prefix}{}", api.path)
    };
    json!({
        "project_id": project_id,
        "target_type": "api",
        "target_id": target_id,
        "parent_id": parent_id,
        "name": api.display_name(),
        "description": api.description,
        "version": 0,
        "method": api.method,
        "url": url,
        "protocol": "http/1.1",
        "sort": sort,
        "mark_id": mark_id,
        "request": Value::Object(request),
        "response": { "example": [], "is_check_result": 0 },
    })
}

/// 参数过滤名单：每行一个参数名，上传时这些参数直接丢掉。
pub fn filtered_params() -> Vec<String> {
    let Some(raw) = host::setting_string("paramFilterList") else {
        return Vec::new();
    };
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.to_string())
        .collect()
}

/// 参数映射：`原名=目标名`，上传时按映射改名。
pub fn param_mapping() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(raw) = host::setting_string("paramMappingList") else {
        return out;
    };
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((from, to)) = line.split_once('=') {
            let (from, to) = (from.trim(), to.trim());
            if !from.is_empty() && !to.is_empty() {
                out.insert(from.to_string(), to.to_string());
            }
        }
    }
    out
}

/// 参数名最终取值：先做映射，再套命名规则。
fn param_key(name: &str, rule: crate::naming::Rule) -> String {
    let mapped = param_mapping()
        .get(name)
        .cloned()
        .unwrap_or_else(|| name.to_string());
    rule.apply(&mapped)
}

/// 设置里的参数命名规则；未配置时保持原样。
pub fn naming_rule() -> crate::naming::Rule {
    host::setting_string("paramNamingRule")
        .and_then(|v| crate::naming::Rule::parse(&v))
        .unwrap_or(crate::naming::Rule::Keep)
}

/// 接口的 target_id：由方法+路径的内容哈希得到的数字，服务端只认数字。
/// 同一个接口重复上传时 id 不变，服务端据此判定「已存在」。
fn target_id(api: &Api) -> u64 {
    param_id(&format!("{} {}", api.method, api.path))
}

/// 上传计划：哪些会新增、哪些已存在。预览和实际上传共用同一套判定，
/// 避免「预览说 3 个新增、实际却跳过了 1 个」。
pub struct Plan<'a> {
    pub fresh: Vec<&'a Api>,
    pub existing: Vec<&'a Api>,
    /// 需要覆盖更新的已有接口及云端 target_id。
    pub updates: Vec<(&'a Api, u64)>,
}

impl<'a> Plan<'a> {
    pub fn summary(&self) -> String {
        if self.fresh.is_empty() && self.updates.is_empty() {
            format!("{} 个接口都已存在于云端，没有新增", self.existing.len())
        } else {
            format!(
                "将新增 {} 个接口，更新 {} 个已有接口，{} 个已存在并跳过",
                self.fresh.len(),
                self.updates.len(),
                self.existing.len()
            )
        }
    }

    /// 逐条列出，预览对话框里直接给用户看。
    pub fn detail(&self) -> String {
        let mut out = String::new();
        // 确认框不适合塞几百行；只列前 40 条，其余用总数说明。
        for a in self.fresh.iter().take(40) {
            out.push_str(&format!("+ {} {}\n", a.method, a.path));
        }
        if self.fresh.len() > 40 {
            out.push_str(&format!("… 另有 {} 个新增接口\n", self.fresh.len() - 40));
        }
        for a in self.existing.iter().take(20) {
            out.push_str(&format!("= {} {}（已存在）\n", a.method, a.path));
        }
        if self.existing.len() > 20 {
            out.push_str(&format!(
                "… 另有 {} 个已存在接口\n",
                self.existing.len() - 20
            ));
        }
        for (a, _) in self.updates.iter().take(20) {
            out.push_str(&format!("~ {} {}（将更新）\n", a.method, a.path));
        }
        if self.updates.len() > 20 {
            out.push_str(&format!("… 另有 {} 个更新接口\n", self.updates.len() - 20));
        }
        out
    }
}

/// 云端接口的最小字段，用于拉取和对照。
#[derive(Clone, Debug)]
pub struct RemoteApi {
    pub name: String,
    pub method: String,
    pub url: String,
    pub description: String,
}

/// 拉取项目下全部接口。字段缺失时留空，不因单条异常中断。
pub fn list_remote(project_id: &str) -> Result<Vec<RemoteApi>, Error> {
    let data = call(
        "GET",
        &format!("/plugin/api/v1/list?project_id={project_id}"),
        None,
    )?;
    let Some(list) = data.get("list").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in list {
        out.push(RemoteApi {
            name: item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            method: item
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .to_string(),
            url: item
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            description: item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
    }
    Ok(out)
}

/// 云端项目下的目录。官方插件的「选择目录」和「自动创建目录」都要用到。
/// 目录没有单独的列表接口，是从接口列表里 `target_type = folder` 的条目收集的。
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: String,
}

/// 云端项目下的一条记录（接口或目录）。
pub struct RemoteEntry {
    pub id: String,
    pub target_type: String,
    pub name: String,
    pub parent: String,
    pub method: String,
    pub url: String,
}

/// 拉取云端项目下的全部记录（接口和目录）。
/// 上传前必须先看这份清单：云端按 target_id 判重，但同名目录/接口也会报 10003，
/// 只比 target_id 会漏掉这类冲突。
pub fn remote_entries(project_id: &str) -> Result<Vec<RemoteEntry>, Error> {
    let data = call(
        "GET",
        &format!("/plugin/api/v1/list?project_id={project_id}"),
        None,
    )?;
    let Some(list) = data.get("list").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in list {
        // target_id 可能是字符串也可能是数字，两种都要认，
        // 否则我们自己上传过的条目会被整条丢掉，判重就失效了。
        let id = match item.get("target_id") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => continue,
        };
        out.push(RemoteEntry {
            id,
            target_type: item
                .get("target_type")
                .and_then(Value::as_str)
                .unwrap_or("api")
                .to_string(),
            name: item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            parent: item
                .get("parent_id")
                .and_then(Value::as_str)
                .unwrap_or("0")
                .to_string(),
            method: item
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            url: item
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        });
    }
    Ok(out)
}

/// 去掉地址里的协议、主机和查询串，只留路径，便于和源码里的路径比较。
pub fn normalize_path(url: &str) -> String {
    let mut rest = url;
    if let Some(pos) = rest.find("://") {
        rest = &rest[pos + 3..];
        if let Some(slash) = rest.find('/') {
            rest = &rest[slash..];
        } else {
            rest = "/";
        }
    }
    if let Some(pos) = rest.find('?') {
        rest = &rest[..pos];
    }
    if rest.is_empty() {
        rest = "/";
    }
    rest.to_string()
}

pub fn folders(project_id: &str) -> Result<Vec<Folder>, Error> {
    let mut out = Vec::new();
    for item in remote_entries(project_id)? {
        if item.target_type != "folder" {
            continue;
        }
        if item.id.is_empty() {
            continue;
        }
        out.push(Folder {
            id: item.id,
            name: item.name,
            parent: item.parent,
        });
    }
    Ok(out)
}

/// 上传目录。服务端按 target_id 建目录，同一个 id 重复提交不会报错，
/// 所以目录可以先于接口上传，失败重试也安全。
pub fn upload_folders(project_id: &str, list: &[Folder]) -> Result<(), Error> {
    if list.is_empty() {
        return Ok(());
    }
    let apis: Vec<Value> = list
        .iter()
        .map(|f| {
            json!({
                "project_id": project_id,
                "target_type": "folder",
                "target_id": f.id,
                "name": f.name,
                "parent_id": f.parent,
                "version": 0,
                "sort": 0,
                "mark_id": "1",
            })
        })
        .collect();
    let body = json!({ "apis": apis, "response_strategy": 1 });
    call("POST", "/plugin/idea/v1/api_upload", Some(body))?;
    Ok(())
}

/// 上传方式：决定云端目录层级，和官方插件的三个选项一一对应。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RouteType {
    /// 自动创建 module 名字和类注释目录。
    ModuleClass,
    /// 自动创建类注释目录。
    Class,
    /// 不自动建目录，接口传到用户指定的目录。
    ChooseDir,
}

pub fn route_type() -> RouteType {
    match host::setting_string("uploadRouteType").as_deref() {
        Some("class") => RouteType::Class,
        Some("choose_dir") => RouteType::ChooseDir,
        _ => RouteType::ModuleClass,
    }
}

/// 设置里的「同步时更新已有接口」开关；未配置时沿用跳过策略。
pub fn update_existing() -> bool {
    matches!(
        host::setting_string("updateExisting")
            .as_deref()
            .map(str::trim),
        Some("1") | Some("true")
    )
}

/// 一个环境：名字 + 若干服务器（名字 + 前缀地址）。
pub struct Env {
    pub name: String,
    pub servers: Vec<(String, String)>,
}

/// 上传环境。服务端要求全下划线字段：`project_id` / `env_list` / `server_list` / `pre_url`。
pub fn create_env(project_id: &str, envs: &[Env]) -> Result<String, Error> {
    let list: Vec<Value> = envs
        .iter()
        .map(|e| {
            let servers: Vec<Value> = e
                .servers
                .iter()
                .map(|(name, url)| json!({ "name": name, "pre_url": url }))
                .collect();
            json!({ "name": e.name, "server_list": servers })
        })
        .collect();
    let body = json!({ "project_id": project_id, "env_list": list });
    let data = call("POST", "/plugin/idea/v1/create_env", Some(body))?;
    // 服务端回的是服务器列表（含分配到的 server_id），这里转成一句话给用户看。
    let servers = data
        .get("server_list")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|s| {
                    let name = s.get("name").and_then(Value::as_str)?;
                    Some(name.to_string())
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(if servers.is_empty() {
        "环境已上传".to_string()
    } else {
        format!("环境已上传，服务器：{}", servers.join("、"))
    })
}

/// 生成分享链接。
pub fn share_link(project_id: &str) -> Result<String, Error> {
    let data = call(
        "GET",
        &format!("/plugin/idea/v1/share?project_id={project_id}"),
        None,
    )?;
    data.get("url")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| Error::Failed("云端没有返回分享链接".into()))
}

/// 生成上传计划；`update` 为真时把已存在的接口按云端 target_id 覆盖更新。
/// 判重有两条依据：target_id 相同，或「方法 + 路径」相同。
/// 云端同名接口会返回 10003 让整批失败，只比 target_id 会漏掉早期用其它
/// id 规则上传过的接口，所以两条都要看。
pub fn plan_with_update<'a>(apis: &'a [Api], remote: &[RemoteEntry], update: bool) -> Plan<'a> {
    let mut ids: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut path_ids: HashMap<String, u64> = HashMap::new();
    for entry in remote {
        // 云端 id 写法不统一：老的是十六进制字符串，新的是十进制数字，两种都收集。
        if let Ok(n) = entry.id.parse::<u64>() {
            ids.insert(n);
        }
        if let Ok(n) = u64::from_str_radix(&entry.id, 16) {
            ids.insert(n);
        }
        if entry.target_type == "api" {
            let key = format!(
                "{} {}",
                entry.method.to_ascii_uppercase(),
                normalize_path(&entry.url)
            );
            // `123456789` 同时能被十六进制解析；纯数字按十进制优先，
            // 只有带 a-f 字母的历史十六进制 id 才走十六进制。
            let preferred = if entry.id.chars().all(|c| c.is_ascii_digit()) {
                entry.id.parse::<u64>().ok()
            } else {
                u64::from_str_radix(&entry.id, 16).ok()
            };
            if let Some(n) = preferred {
                path_ids.entry(key.clone()).or_insert(n);
            }
            paths.insert(key);
        }
    }
    let mut fresh = Vec::new();
    let mut already = Vec::new();
    let mut updates = Vec::new();
    for a in apis {
        let key = format!("{} {}", a.method.to_ascii_uppercase(), a.path);
        if ids.contains(&target_id(a)) || paths.contains(&key) {
            if update {
                if let Some(id) = path_ids.get(&key).copied().or_else(|| {
                    let target = target_id(a);
                    ids.contains(&target).then_some(target)
                }) {
                    updates.push((a, id));
                } else {
                    already.push(a);
                }
            } else {
                already.push(a);
            }
        } else {
            fresh.push(a);
        }
    }
    Plan {
        fresh,
        existing: already,
        updates,
    }
}

/// 上传一批接口。`parents` 是每个接口自己的上级目录 id，
/// 按「方法 + 路径」索引；没有的接口落到 `parent_id`（默认 "0" 即项目根目录）。
pub fn upload(
    plan: &Plan<'_>,
    project_id: &str,
    parent_id: &str,
    parents: &HashMap<String, String>,
    classes: &HashMap<String, ClassInfo>,
    root: Option<&str>,
) -> Result<String, Error> {
    if plan.fresh.is_empty() && plan.existing.is_empty() && plan.updates.is_empty() {
        return Err(Error::Invalid("没有可上传的接口".into()));
    }
    // 复用用户确认的计划，避免二次查询云端让实际上传集合与预览不同。
    if plan.fresh.is_empty() && plan.updates.is_empty() {
        return Ok(plan.summary());
    }
    // 把待新增与待更新的接口合并成一个批次，服务端按 target_id 识别同一个接口。
    let mut items: Vec<(&Api, u64)> = plan.fresh.iter().map(|a| (*a, target_id(a))).collect();
    items.extend(plan.updates.iter().map(|(a, id)| (*a, *id)));
    let strategy: i64 = host::setting_string("responseStrategy")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(1);
    let body = json!({
        "apis": items
            .iter()
            .enumerate()
            .map(|(i, (a, id))| {
                let key = format!("{} {}", a.method, a.path);
                let parent = parents.get(&key).map(String::as_str).unwrap_or(parent_id);
                api_json(a, project_id, parent, *id, i, classes)
            })
            .collect::<Vec<_>>(),
        "response_strategy": strategy,
    });
    let total_fresh = plan.fresh.len();
    let total_updates = plan.updates.len();
    let mut uploaded = 0usize;
    let mut updated = 0usize;
    let mut failed: Vec<String> = Vec::new();
    let _data = match call("POST", "/plugin/idea/v1/api_upload", Some(body)) {
        Ok(data) => {
            uploaded = total_fresh;
            updated = total_updates;
            data
        }
        Err(first) => {
            // 整批失败通常是个别接口冲突（例如云端已有同名接口）。
            // 逐个重试定位问题项并跳过其余的，比整批放弃更有用。
            for (i, (a, id)) in items.iter().enumerate() {
                let key = format!("{} {}", a.method, a.path);
                let parent = parents.get(&key).map(String::as_str).unwrap_or(parent_id);
                let single = json!({
                    "apis": [api_json(a, project_id, parent, *id, i, classes)],
                    "response_strategy": strategy,
                });
                match call("POST", "/plugin/idea/v1/api_upload", Some(single)) {
                    Ok(_) => {
                        if i < total_fresh {
                            uploaded += 1;
                        } else {
                            updated += 1;
                        }
                    }
                    Err(e) => {
                        let text = e.to_string();
                        // 服务端不支持覆盖更新时保留原接口，提示用户而不是整批失败。
                        if i >= total_fresh && text.contains("10003") {
                            failed
                                .push(format!("{} {}（云端拒绝更新：{}）", a.method, a.path, text));
                        } else {
                            failed.push(format!("{} {}（{}）", a.method, a.path, text));
                        }
                    }
                }
            }
            if uploaded + updated == 0 && failed.is_empty() {
                return Err(first);
            }
            if uploaded + updated == 0 {
                return Err(Error::Failed(format!(
                    "上传失败：\n- {}",
                    failed.join("\n- ")
                )));
            }
            // 逐条重试成功但没有服务端汇总数据；后续统计以本地计数为准。
            json!({})
        }
    };
    let skipped = plan.existing.len();
    let mut msg = format!("已上传 {uploaded} 个新增接口，更新 {updated} 个已有接口");
    if skipped > 0 {
        msg.push_str(&format!("，{skipped} 个已存在并跳过"));
    }
    if !failed.is_empty() {
        msg.push_str(&format!("，{} 个失败", failed.len()));
    }
    // 按项目模块统计导入结果，用户可以直接看出哪个模块没有同步成功。
    let mut module_stats: std::collections::BTreeMap<String, (usize, usize, usize, usize)> =
        std::collections::BTreeMap::new();
    let module_name = |api: &Api| -> String {
        root.map(|r| crate::view::module_of(&api.file, r))
            .unwrap_or_else(|| "(根目录)".into())
    };
    for (i, (a, _)) in items.iter().enumerate() {
        let stat = module_stats.entry(module_name(a)).or_default();
        let failed_item = failed
            .iter()
            .any(|line| line.starts_with(&format!("{} {}", a.method, a.path)));
        if i < total_fresh {
            if failed_item {
                stat.3 += 1;
            } else {
                stat.0 += 1;
            }
        } else if failed_item {
            stat.2 += 1;
        } else {
            stat.1 += 1;
        }
    }
    for a in &plan.existing {
        let stat = module_stats.entry(module_name(a)).or_default();
        stat.2 += 1;
    }
    if !module_stats.is_empty() {
        msg.push_str("\n分模块统计：");
        for (module, (new_count, upd_count, skip_count, fail_count)) in module_stats {
            msg.push_str(&format!(
                "\n- {module}：新增 {new_count}，更新 {upd_count}，跳过 {skip_count}，失败 {fail_count}"
            ));
        }
    }
    if !failed.is_empty() {
        msg.push_str("\n失败明细：");
        for item in failed.iter().take(5) {
            msg.push_str(&format!("\n- {item}"));
        }
    }
    Ok(msg)
}
