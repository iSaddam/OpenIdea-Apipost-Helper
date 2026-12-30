//! Search Everywhere 使用已扫描的轻量接口索引，搜索时不扫描 Controller 或解析 DTO。

use std::collections::{HashMap, HashSet};

use openidea_plugin::search::{SearchItem, SearchPage, SearchTarget};
use openidea_plugin::{Location, Position, Project, Range};
use serde_json::{Value, json};

use crate::scan::{Api, matches_route_text};

pub const CATEGORY: &str = "apipost";
pub const ACTION_COMMAND: &str = "search-api-actions";
pub const KEY_PREFIX: &str = "apipost-route:";
const CACHE_VERSION: u64 = 1;

pub fn api_id(api: &Api) -> String {
    let identity = format!(
        "{}\0{}\0{}\0{}\0{}\0{}\0{}",
        api.file, api.package, api.class_name, api.line, api.column, api.method, api.path
    );
    format!("{KEY_PREFIX}{:x}", md5::compute(identity.as_bytes()))
}

struct Entry {
    id: String,
    method: String,
    path: String,
    summary: String,
    handler: String,
    class_name: String,
    description: String,
    file: String,
    line: u32,
    column: u32,
}

impl Entry {
    fn from_api(api: &Api) -> Self {
        Self {
            id: api_id(api),
            method: api.method.clone(),
            path: api.path.clone(),
            summary: api.display_name(),
            handler: api.name.clone(),
            class_name: api.class_name.clone(),
            description: api.description.clone(),
            file: api.file.clone(),
            line: api.line,
            column: api.column,
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id, "method": self.method, "path": self.path, "summary": self.summary,
            "handler": self.handler, "className": self.class_name, "description": self.description,
            "file": self.file, "line": self.line, "column": self.column,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let string = |key: &str| value.get(key)?.as_str().map(str::to_owned);
        let number = |key: &str| u32::try_from(value.get(key)?.as_u64()?).ok();
        Some(Self {
            id: string("id")?,
            method: string("method")?,
            path: string("path")?,
            summary: string("summary")?,
            handler: string("handler")?,
            class_name: string("className")?,
            description: string("description")?,
            file: string("file")?,
            line: number("line")?,
            column: number("column")?,
        })
    }

    fn rank(&self, needle: &str) -> Option<u8> {
        if needle.is_empty() {
            return Some(0);
        }
        let name = self.summary.to_lowercase();
        let path = self.path.to_lowercase();
        if name == needle || path == needle {
            return Some(0);
        }
        if name.contains(needle) || path.contains(needle) {
            return Some(1);
        }
        if matches_route_text(&self.summary, &self.path, needle) {
            return Some(2);
        }
        if [&self.handler, &self.class_name, &self.description]
            .iter()
            .any(|text| text.to_lowercase().contains(needle))
        {
            return Some(3);
        }
        None
    }

    fn item(&self, actions: bool) -> SearchItem {
        let title = format!("{} · {} {}", self.summary, self.method, self.path);
        let title = if actions {
            format!("操作 · {title}")
        } else {
            title
        };
        let position = Position::new(self.line, self.column);
        SearchItem {
            id: self.id.clone(),
            title: display_text(&title, 1024),
            description: Some(display_text(
                &format!(
                    "{}:{} · {}",
                    self.file,
                    self.line.saturating_add(1),
                    self.handler
                ),
                4096,
            )),
            target: if actions {
                SearchTarget::Command {
                    id: ACTION_COMMAND.into(),
                    arg: Some(self.id.clone()),
                }
            } else {
                SearchTarget::Location(Location {
                    path: self.file.clone(),
                    range: Range::new(position, position),
                })
            },
        }
    }
}

fn display_text(value: &str, limit: usize) -> String {
    let mut result = String::new();
    for ch in value.chars() {
        if result.len() + ch.len_utf8() > limit {
            break;
        }
        result.push(if ch.is_control() { ' ' } else { ch });
    }
    result
}

// 实现计划：复用项目接口索引，按名称与路径匹配、限量返回源码位置或接口操作命令。
pub struct SearchIndex {
    pub root: String,
    entries: Vec<Entry>,
}

impl SearchIndex {
    pub fn from_apis(root: &str, apis: &[Api]) -> Self {
        Self {
            root: crate::normalize_project_root(root).into(),
            entries: apis
                .iter()
                .filter(|api| !api.ignored && !api.file.is_empty())
                .map(Entry::from_api)
                .collect(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "root": self.root,
            "searchVersion": CACHE_VERSION,
            "endpoints": self.entries.iter().map(Entry::to_json).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(root: &str, text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text).ok()?;
        if value.get("searchVersion")?.as_u64()? != CACHE_VERSION
            || crate::normalize_project_root(value.get("root")?.as_str()?) != root
        {
            return None;
        }
        let entries = value
            .get("endpoints")?
            .as_array()?
            .iter()
            .map(Entry::from_json)
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            root: root.into(),
            entries,
        })
    }

    pub fn search(&self, project: &Project, query: &str, limit: u32) -> SearchPage {
        if limit == 0 {
            return SearchPage::default();
        }
        let query = query.trim();
        let action_query = query
            .strip_prefix("操作:")
            .or_else(|| query.strip_prefix("操作："));
        let needle = action_query.unwrap_or(query).trim().to_lowercase();
        let mut matches: Vec<_> = self
            .entries
            .iter()
            .filter_map(|entry| entry.rank(&needle).map(|rank| (rank, entry)))
            .collect();
        matches.sort_by_key(|(rank, _)| *rank);
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut files = HashMap::new();
        for (_, entry) in matches {
            if !seen.insert(&entry.id)
                || !*files
                    .entry(&entry.file)
                    .or_insert_with(|| project.exists(&entry.file).unwrap_or(false))
            {
                continue;
            }
            if items.len() == limit.min(200) as usize {
                return SearchPage {
                    items,
                    has_more: true,
                };
            }
            items.push(entry.item(action_query.is_some()));
        }
        SearchPage {
            items,
            has_more: false,
        }
    }
}

/// 首次安装或旧版仅有补全缓存时，提供显式刷新的入口，避免搜索回调超时。
pub fn refresh_hint(limit: u32) -> SearchPage {
    if limit == 0 {
        return SearchPage::default();
    }
    SearchPage {
        items: vec![SearchItem {
            id: "apipost-refresh-index".into(),
            title: "刷新 Apipost 接口索引".into(),
            description: Some("扫描项目接口后即可搜索名称和地址".into()),
            target: SearchTarget::Command {
                id: "refresh".into(),
                arg: None,
            },
        }],
        has_more: false,
    }
}
