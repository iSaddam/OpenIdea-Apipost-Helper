//! 手动 APIs：与自动扫描接口分开，支持目录层级和接口级操作。

use std::collections::{BTreeMap, HashSet};

use openidea_plugin::views::{Body, Button, TreeItem, View};

use crate::scan::ManualApi;

pub const VIEW: &str = "manual";
pub const ROOT: &str = "manual-root";

/// 树节点 key 只带稳定 id，方法/路径变化时选中关系不会串。
pub fn item_key(id: &str) -> String {
    format!("mt:{id}")
}

pub fn parse_key(key: &str) -> Option<&str> {
    key.strip_prefix("mt:")
}

pub fn render(entries: &[ManualApi], collapsed: &HashSet<String>, hint: &str) -> View {
    let api_count = entries.iter().filter(|entry| entry.is_api()).count();
    let mut by_parent: BTreeMap<&str, Vec<&ManualApi>> = BTreeMap::new();
    for entry in entries {
        by_parent.entry(entry.parent.as_str()).or_default().push(entry);
    }
    for children in by_parent.values_mut() {
        children.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.name.cmp(&b.name)));
    }

    let mut items = vec![
        TreeItem::new(ROOT, &format!("手动 APIs ({api_count})"))
            .icon("folder")
            .detail(&format!("{api_count} 个接口"))
            .expandable(!collapsed.contains(ROOT)),
    ];
    let mut visited = HashSet::new();
    append_children("0", ROOT, &by_parent, collapsed, &mut visited, &mut items);
    if entries.is_empty() {
        items.push(
            TreeItem::new("manual-empty", "还没有手动接口，点「新建接口」开始。")
                .parent(ROOT)
                .icon("info"),
        );
    }

    View::new(Body::Tree(items))
        .button(Button::new("add-manual", "新建接口").icon("new"))
        .button(Button::new("add-manual-folder", "新建目录").icon("folder"))
        .button(Button::new("expand-all", "全部展开").icon("expand"))
        .button(Button::new("collapse-all", "全部折叠").icon("collapse"))
        .button(Button::new("upload", "上传").icon("export"))
        .button(Button::new("pull", "拉取云端").icon("refresh"))
        .button(Button::new("upload-settings", "上传设置").icon("settings"))
        .button(Button::new("settings", "设置").icon("settings"))
        .status(hint)
}

fn append_children(
    parent: &str,
    parent_key: &str,
    by_parent: &BTreeMap<&str, Vec<&ManualApi>>,
    collapsed: &HashSet<String>,
    visited: &mut HashSet<String>,
    items: &mut Vec<TreeItem>,
) {
    let Some(children) = by_parent.get(parent) else { return };
    for entry in children {
        // 损坏数据可能形成环，遇到重复 id 就跳过，避免树递归不返回。
        if !visited.insert(entry.id.clone()) {
            continue;
        }
        let key = item_key(&entry.id);
        if entry.folder {
            let count = count_apis(entry, by_parent, &mut HashSet::new());
            items.push(
                TreeItem::new(&key, &entry.name)
                    .parent(parent_key)
                    .icon("folder")
                    .detail(&format!("{count} 个接口"))
                    .expandable(!collapsed.contains(&key)),
            );
            append_children(&entry.id, &key, by_parent, collapsed, visited, items);
        } else {
            items.push(
                TreeItem::new(&key, &entry.name)
                    .parent(parent_key)
                    .icon("method")
                    .detail(&format!("{} {}", entry.method, entry.path)),
            );
        }
    }
}

fn count_apis(entry: &ManualApi, by_parent: &BTreeMap<&str, Vec<&ManualApi>>, seen: &mut HashSet<String>) -> usize {
    if !seen.insert(entry.id.clone()) {
        return 0;
    }
    by_parent
        .get(entry.id.as_str())
        .map(|children| {
            children
                .iter()
                .map(|child| if child.folder { count_apis(child, by_parent, seen) } else { 1 })
                .sum()
        })
        .unwrap_or(0)
}

pub fn container_keys(entries: &[ManualApi]) -> HashSet<String> {
    let mut keys = HashSet::from([ROOT.to_string()]);
    for entry in entries.iter().filter(|entry| entry.folder) {
        keys.insert(item_key(&entry.id));
    }
    keys
}

/// 手工接口选中时新节点挂到它的同级目录，目录选中时挂到其下。
pub fn parent_of_arg(arg: Option<&str>, entries: &[ManualApi]) -> String {
    let Some(id) = arg.and_then(parse_key) else { return "0".into() };
    entries
        .iter()
        .find(|entry| entry.id == id)
        .map(|entry| if entry.folder { entry.id.clone() } else { entry.parent.clone() })
        .unwrap_or_else(|| "0".into())
}

pub fn next_sort(entries: &[ManualApi], parent: &str) -> u64 {
    entries.iter().filter(|entry| entry.parent == parent).map(|entry| entry.sort).max().unwrap_or(0) + 1
}
