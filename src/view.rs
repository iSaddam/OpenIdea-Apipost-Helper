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
    // 不同模块下可能有同名类，key 必须带上模块才唯一，否则树节点会串。
    format!("c:{}|{}", api.class_name, api.file)
}

pub fn package_key(pkg: &str, module: &str) -> String {
    format!("p:{module}|{pkg}")
}

/// 模块节点 key：官方树是「模块 › 包 › 类 › 接口」四层。
pub fn module_key(module: &str) -> String {
    format!("m:{module}")
}

/// 手工接口在树里的 key，和扫描出来的接口区分开，避免行号 0 撞车。
pub fn manual_endpoint_key(api: &Api) -> String {
    format!("manual:{} {}", api.method, api.path)
}

/// 从接口文件路径推断模块：取项目根下第一层目录，Maven 多模块项目常用它区分。
/// `root` 是项目根的绝对路径，扫描结果里的路径是绝对路径，必须先裁掉根目录，
/// 否则第一层会变成用户目录名（如 `Users`）。
pub fn module_of(file: &str, root: &str) -> String {
    // 项目根可能带尾斜杠，裁剪前先去掉，否则前缀匹配会失败。
    let root = root.trim_end_matches('/');
    let relative = file.strip_prefix(root).unwrap_or(file).trim_start_matches('/');
    let parts: Vec<&str> = relative.split('/').filter(|p| !p.is_empty()).collect();
    match parts.len() {
        0 | 1 => "(根目录)".to_string(),
        _ => parts[0].to_string(),
    }
}

/// 按模块 › 包 › 类分组，和官方树层级一致。
fn group_by_module<'a>(
    apis: &'a [&'a Api],
    root: &str,
) -> BTreeMap<String, BTreeMap<String, BTreeMap<String, Vec<&'a Api>>>> {
    let mut out: BTreeMap<String, BTreeMap<String, BTreeMap<String, Vec<&'a Api>>>> = BTreeMap::new();
    for api in apis {
        let module = module_of(&api.file, root);
        let pkg = if api.package.is_empty() { "(默认包)".to_string() } else { api.package.clone() };
        out.entry(module).or_default().entry(pkg).or_default().entry(api.class_name.clone()).or_default().push(api);
    }
    for packages in out.values_mut() {
        for classes in packages.values_mut() {
            for list in classes.values_mut() {
                list.sort_by(|a, b| a.path.cmp(&b.path).then(a.method.cmp(&b.method)));
            }
        }
    }
    out
}

/// 收集所有可折叠节点，供“全部折叠”一次写入。
pub fn container_keys(apis: &[Api], root: &str) -> HashSet<String> {
    let refs: Vec<&Api> = apis.iter().collect();
    let grouped = group_by_module(&refs, root);
    let mut keys = HashSet::new();
    for (module, packages) in grouped {
        keys.insert(module_key(&module));
        for (package, classes) in packages {
            keys.insert(package_key(&package, &module));
            for list in classes.values() {
                if let Some(first) = list.first() {
                    keys.insert(controller_key(first));
                }
            }
        }
    }
    keys
}

/// 渲染整棵树；`collapsed` 记录用户收起的节点，`hint` 是底部的扫描范围说明。
pub fn render(apis: &[Api], collapsed: &HashSet<String>, hint: &str, root: &str, query: &str) -> View {
    let mut items = Vec::new();
    if apis.is_empty() {
        return View::message("没有扫描到 Spring 接口。确认项目里有 @RestController，然后点刷新。")
            .button(Button::new("refresh", "刷新").icon("refresh"))
            .button(Button::new("settings", "设置").icon("settings"));
    }

    // 树内搜索和官方一致：按名称、路径、注释匹配，命中后只保留相关节点。
    let matched: Vec<&Api> = apis
        .iter()
        .filter(|a| {
            query.trim().is_empty()
                || a.name.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                || a.path.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                || a.summary.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                || a.description.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
        })
        .collect();
    let grouped = group_by_module(&matched, root);
    for (module, packages) in grouped {
        let mk = module_key(&module);
        let module_count: usize = packages.values().map(|classes| classes.values().map(Vec::len).sum::<usize>()).sum();
        items.push(
            TreeItem::new(&mk, &module)
                .icon("module")
                .detail(&format!("{module_count} 个接口"))
                .expandable(!collapsed.contains(&mk)),
        );
        for (pkg, classes) in packages {
            let pk = package_key(&pkg, &module);
            let count: usize = classes.values().map(Vec::len).sum();
            items.push(
                TreeItem::new(&pk, &pkg)
                    .parent(&mk)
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
                    let label = if api.deprecated { format!("{label}（已废弃）") } else { label };
                    // 备注取 Javadoc 正文，官方树的备注列即来自这里。
                    let note = api.description.lines().next().unwrap_or("").trim().to_string();
                    items.push(
                        TreeItem::new(&endpoint_key(api), &label)
                            .parent(&ck)
                            .icon(method_icon(&api.method))
                            .detail(&if note.is_empty() {
                                format!("{} {}", api.method, api.path)
                            } else {
                                format!("{} {} · {}", api.method, api.path, note)
                            }),
                    );
                }
            }
        }
    }
    let env = format!("环境：{}", crate::debug::selected_env_name());
    View::new(Body::Tree(items))
        .button(Button::new("refresh", "刷新").icon("refresh"))
        .button(Button::new("search", "搜索").icon("search"))
        .button(Button::new("expand-all", "全部展开").icon("expand"))
        .button(Button::new("collapse-all", "全部折叠").icon("collapse"))
        .button(Button::new("env", &env).icon("web"))
        .button(Button::new("global-params", "全局参数").icon("settings"))
        .button(Button::new("upload", "全部上传").icon("export"))
        .button(Button::new("http", "生成 .http").icon("web"))
        .button(Button::new("share", "分享").icon("export"))
        .button(Button::new("upload-settings", "上传设置").icon("settings"))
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

