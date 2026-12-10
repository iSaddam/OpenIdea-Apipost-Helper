//! 接口树：包 › Controller › 接口。
//! 树的 key 里带上定位信息，命令和右键菜单只靠 key 就能找回对应接口，
//! 不必依赖实例内存（插件空闲被回收后仍能工作）。

use std::collections::{BTreeMap, HashSet};

use openidea_plugin::views::{Body, Button, TreeItem, View, ViewEvent};

use crate::scan::Api;

pub const VIEW: &str = "endpoints";

/// 接口行的 key：`e:<行号>:<方法>:<路径>`。行号在前，避免路径里的冒号干扰解析。
pub fn endpoint_key(api: &Api) -> String {
    format!("e:{}:{}:{}", api.line, api.method, api.path)
}

/// 从 key 里解析出 (行号, 方法, 路径)。
pub fn parse_endpoint_key(key: &str) -> Option<(u32, String, String)> {
    let rest = key.strip_prefix("e:")?;
    let mut parts = rest.splitn(3, ':');
    let line = parts.next()?.parse().ok()?;
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    Some((line, method, path))
}

pub fn controller_key(api: &Api) -> String {
    format!("c:{}", api.class_name)
}

pub fn package_key(pkg: &str) -> String {
    format!("p:{pkg}")
}

/// 按包和类分组，保持稳定顺序，避免每次刷新树都跳动。
fn group(apis: &[Api]) -> BTreeMap<String, BTreeMap<String, Vec<&Api>>> {
    let mut out: BTreeMap<String, BTreeMap<String, Vec<&Api>>> = BTreeMap::new();
    for api in apis {
        let pkg = if api.package.is_empty() { "(默认包)".to_string() } else { api.package.clone() };
        out.entry(pkg).or_default().entry(api.class_name.clone()).or_default().push(api);
    }
    for classes in out.values_mut() {
        for list in classes.values_mut() {
            list.sort_by(|a, b| a.path.cmp(&b.path).then(a.method.cmp(&b.method)));
        }
    }
    out
}

/// 渲染整棵树；`collapsed` 记录用户收起的节点，`hint` 是底部的扫描范围说明。
pub fn render(apis: &[Api], collapsed: &HashSet<String>, hint: &str) -> View {
    let mut items = Vec::new();
    if apis.is_empty() {
        return View::message("没有扫描到 Spring 接口。确认项目里有 @RestController，然后点刷新。")
            .button(Button::new("refresh", "刷新").icon("refresh"))
            .button(Button::new("settings", "设置").icon("settings"));
    }

    let grouped = group(apis);
    for (pkg, classes) in grouped {
        let pk = package_key(&pkg);
        let count: usize = classes.values().map(Vec::len).sum();
        items.push(
            TreeItem::new(&pk, &pkg)
                .icon("package")
                .detail(&format!("{count} 个接口"))
                .expandable(!collapsed.contains(&pk)),
        );
        for (class, list) in classes {
            let ck = controller_key(list[0]);
            items.push(
                TreeItem::new(&ck, &class)
                    .parent(&pk)
                    .icon("class")
                    .detail(&format!("{} 个接口", list.len()))
                    .expandable(!collapsed.contains(&ck)),
            );
            for api in list {
                let label = if api.summary.is_empty() { api.name.clone() } else { api.summary.clone() };
                items.push(
                    TreeItem::new(&endpoint_key(api), &label)
                        .parent(&ck)
                        .icon(method_icon(&api.method))
                        .detail(&format!("{} {}", api.method, api.path)),
                );
            }
        }
    }

    View::new(Body::Tree(items))
        .button(Button::new("refresh", "刷新").icon("refresh"))
        .button(Button::new("upload", "全部上传").icon("export"))
        .button(Button::new("http", "生成 .http").icon("web"))
        .button(Button::new("settings", "设置").icon("settings"))
        .status(hint)
}

fn method_icon(method: &str) -> &'static str {
    match method {
        "GET" => "method",
        "POST" => "method",
        "PUT" => "method",
        "DELETE" => "method",
        "PATCH" => "method",
        _ => "method",
    }
}

/// 把展开/收起写进集合，下次 render 时保持状态。
pub fn track(event: &ViewEvent, collapsed: &mut HashSet<String>) {
    match event {
        ViewEvent::Expand(key) => {
            collapsed.remove(key);
        }
        ViewEvent::Collapse(key) => {
            collapsed.insert(key.clone());
        }
        _ => {}
    }
}

