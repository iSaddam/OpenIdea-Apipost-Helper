//! Apipost Helper for OpenIDEA: 扫描 Spring Controller，形成接口树，
//! 一键生成内置 HTTP Client 请求，或同步到 Apipost 云端。

mod apipost;
mod debug;
mod debug_view;
mod endpoint_search;
mod export;
mod http_file;
mod jar;
mod manual_view;
mod naming;
mod scan;
mod view;
mod web_view;

use std::collections::{HashMap, HashSet};

use openidea_plugin::details::{Details, Pane, Tab};
use openidea_plugin::endpoints::{Endpoint, EndpointsProvider};
use openidea_plugin::providers::{CompletionItem, CompletionKind, Document, LineMarker, Providers};
use openidea_plugin::search::{SearchPage, SearchProvider};
use openidea_plugin::views::{Button, View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Error, Event, EventKind, Invocation, Location, NotificationLevel, PickItem, Plugin, Position,
    Range, host, register_plugin,
};

use scan::{Api, ClassInfo};

/// Controller 文件上限：真到几千个 Controller 的项目，全量扫也没有意义，
/// 不如把预算留给响应速度。
const MAX_CONTROLLER_FILES: usize = 4_000;
const KEY_PROJECT: &str = "apipost.project";
const KEY_PROJECT_LABEL: &str = "apipost.projectLabel";
const KEY_MANUAL: &str = "apipost.manualApis";
const KEY_MANUAL_NEXT_ID: &str = "apipost.manualNextId";
/// 接口路径缓存，供 .http 补全在 50ms 预算内直接读取，不重新扫项目。
const KEY_ENDPOINT_CACHE: &str = "apipost.endpoints.cache";
/// 项目根去掉末尾分隔符，避免 `/a` 与 `/a/` 生成两份缓存。
fn normalize_project_root(root: &str) -> &str {
    root.trim_end_matches(['/', '\\'])
}

/// `.http` 补全缓存按项目根隔离的存储键。
fn endpoints_cache_key(root: &str) -> String {
    format!(
        "{KEY_ENDPOINT_CACHE}.{:x}",
        md5::compute(normalize_project_root(root).as_bytes())
    )
}
/// 「记录」标签页的视图 id，与 plugin.toml 中的 views 对应。
const RECORDS_VIEW: &str = "records";

#[derive(Default)]
pub struct Main {
    /// 用户收起的树节点，只在当前实例里记，丢了也只是重新展开。
    collapsed: HashSet<String>,
    /// 手动 APIs 的展开状态与自动接口树分开保存。
    manual_collapsed: HashSet<String>,
    /// 手动 APIs 当前选中的目录或接口。
    manual_selection: Option<String>,
    /// 上次扫描结果，按项目根路径缓存，切窗口时不会串数据。
    cache: Option<Cached>,
    /// Search Everywhere 单独使用轻量索引，避免在搜索回调中构建 DTO。
    search_index: Option<endpoint_search::SearchIndex>,
    /// Web 自动接口树当前选中的节点。
    auto_selection: Option<String>,
    /// 调试台草稿与历史；只在当前实例里保存，重启后历史从插件目录恢复。
    debug: debug::Debugger,
    /// 调试台当前选中的接口 key。
    debug_key: Option<String>,
    /// 调试台搜索关键字。
    debug_query: String,
    /// 接口树搜索关键字（官方为树内搜索，可搜注释）。
    tree_query: String,
    /// 手工添加的接口，保存在插件存储里。
    manual: Vec<scan::ManualApi>,
    request_page: debug_view::RequestPage,
    /// 响应区的 Pretty / Raw / Preview / Header / Cookie 子页签。
    response_tab: debug_view::ResponseTab,
    /// 是否正在查看当前接口的发送历史。
    debug_history: bool,
    /// 历史列表中选中的记录。
    debug_history_index: Option<usize>,
    /// 参数表当前选中的行，选择文件时需要。
    debug_table_row: Option<u32>,
    /// 当前打开的保存记录。
    debug_record: Option<usize>,
    /// 从搜索操作中打开接口模型时，指示 Web 面板切换到模型页。
    next_web_tab: Option<String>,
}

struct Cached {
    root: String,
    apis: Vec<Api>,
    classes: HashMap<String, ClassInfo>,
    constants: HashMap<String, String>,
    /// 树底部显示扫描范围，便于判断有没有漏扫。
    hint: String,
}

impl Main {
    /// 按 key 找接口；调试台和命令共用同一套解析。
    fn find_api(&self, key: &str) -> Option<Api> {
        self.all_apis().into_iter().find(|a| {
            if a.file.is_empty() {
                view::manual_endpoint_key(a) == key
            } else {
                view::endpoint_key(a) == key
            }
        })
    }

    /// 手动接口优先恢复上次保存的请求；不存在时退回默认草稿。
    fn draft_for(
        &self,
        key: &str,
        api: &Api,
        classes: &HashMap<String, ClassInfo>,
    ) -> debug::Draft {
        let draft = self.debug.draft(key, api, classes);
        if !api.file.is_empty() || self.debug.has_draft(key) {
            return draft;
        }
        let storage_key = format!("apipost.manualDraft.{key}");
        host::storage::get(&storage_key)
            .ok()
            .flatten()
            .and_then(|text| debug::Draft::from_storage_json(&text))
            .unwrap_or(draft)
    }

    /// 找到光标所在方法按声明顺序排列的全部接口。
    fn editor_routes(&self, ctx: &Invocation) -> Result<Vec<Api>, Error> {
        let editor = ctx.editor().ok_or("把光标放到 Spring 接口方法上")?;
        let path = editor.path();
        let document = editor.document()?;
        let cursor = editor
            .selections()?
            .first()
            .map(|range| range.start)
            .unwrap_or_default();
        let mut constants = self
            .cache
            .as_ref()
            .map(|cached| cached.constants.clone())
            .unwrap_or_default();
        constants.extend(scan::scan_constants(&document.text));
        let (apis, classes) = scan::scan_text_with(&path, &document.text, &constants);
        let routes = scan::routes_at_cursor(&apis, &path, &document.text, cursor);
        if !routes.is_empty() {
            return Ok(routes.into_iter().cloned().collect());
        }
        // 非 Controller 接口的映射由实现它的 Controller 决定，复用项目扫描结果。
        let inherited = classes
            .iter()
            .filter(|class| class.is_interface)
            .any(|class| {
                !scan::routes_at_cursor(&class.methods, &path, &document.text, cursor).is_empty()
            });
        if inherited {
            if let Some(cached) = &self.cache {
                let routes = scan::routes_at_cursor(&cached.apis, &path, &document.text, cursor);
                if !routes.is_empty() {
                    return Ok(routes.into_iter().cloned().collect());
                }
            }
        }
        Err("把光标放到 Spring 接口方法上".into())
    }

    fn api_at_editor(&self, ctx: &Invocation) -> Option<Api> {
        self.editor_routes(ctx).ok()?.into_iter().next()
    }

    /// 接口树中的任一路由均可回到同一个源码方法的全部路由。
    fn routes_for<'a>(&'a self, api: &'a Api) -> Vec<&'a Api> {
        if !api.file.is_empty() {
            if let Some(cached) = &self.cache {
                let routes = scan::method_routes(&cached.apis, api);
                if !routes.is_empty() {
                    return routes;
                }
            }
        }
        vec![api]
    }

    /// 当前接口的完整地址：Host 前缀 + 路径。
    fn full_url(&self, api: &Api) -> String {
        format!("{}{}", http_file::default_host(), api.path)
    }

    /// 接口树和搜索操作共用同一套 URL 复制规则。
    fn copy_api_urls(&self, key: &str, api: &Api, op: &str) -> Result<&'static str, Error> {
        let routes = self.routes_for(api);
        let first = routes[0];
        let (text, message) = match op {
            "copyPath" => (first.path.clone(), "URL 已复制。"),
            "copyAllPaths" => (
                routes
                    .iter()
                    .map(|route| route.path.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                "全部 URL 已复制。",
            ),
            _ => {
                let empty = HashMap::new();
                let classes = self
                    .cache
                    .as_ref()
                    .map(|cached| &cached.classes)
                    .unwrap_or(&empty);
                let draft = self.draft_for(key, api, classes);
                (debug::request_url(first, &draft), "完整 URL 已复制。")
            }
        };
        host::copy_to_clipboard(&text)?;
        Ok(message)
    }

    /// 搜索分类的操作结果使用宿主原生选单，复用接口树的命令。
    fn search_api_actions(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let id = arg
            .filter(|id| id.starts_with(endpoint_search::KEY_PREFIX))
            .ok_or("先选择一个 Apipost 接口操作结果")?;
        self.ensure(ctx)?;
        let api = self
            .pick(Some(id))
            .into_iter()
            .next()
            .ok_or("接口已失效，刷新后重试")?;
        let actions = [
            ("debug", "调试接口"),
            ("open-source", "跳到源码"),
            ("open-http", "生成 .http"),
            ("upload", "上传到 Apipost"),
            ("upload-update", "上传或更新到 Apipost"),
            ("preview-model", "查看接口模型"),
            ("export-openapi", "导出 OpenAPI"),
            ("export-markdown", "导出 Markdown"),
            ("copy-url", "复制完整URL"),
            ("copy-path", "复制URL"),
            ("copy-all-paths", "复制全部URL"),
        ];
        let items: Vec<_> = actions
            .iter()
            .map(|(key, label)| PickItem::new(key, label))
            .collect();
        let title = format!("Apipost · {} {}", api.method, api.path);
        let Some(action) = host::pick(&title, &items)? else {
            return Ok(None);
        };
        let key = view::endpoint_key(&api);
        match action.as_str() {
            "copy-url" | "copy-path" | "copy-all-paths" => {
                let op = match action.as_str() {
                    "copy-path" => "copyPath",
                    "copy-all-paths" => "copyAllPaths",
                    _ => "copyUrl",
                };
                Ok(Some(self.copy_api_urls(&key, &api, op)?.into()))
            }
            "debug" | "preview-model" => self.run_command(&action, ctx, Some(&key)),
            "open-source" | "open-http" | "upload" | "upload-update" | "export-openapi"
            | "export-markdown" => self.run_command(&action, ctx, Some(id)),
            _ => Err("未知的 Apipost 接口操作".into()),
        }
    }

    fn scan(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let project = ctx.project().ok_or("先打开一个项目")?;
        let root = project.root()?;
        let out = scan::scan_project(&project, MAX_CONTROLLER_FILES)?;
        let mut hint = format!(
            "{} 个接口 · 扫描 {} 个 Controller 文件",
            out.apis.len(),
            out.files
        );
        if out.jar_classes > 0 {
            hint.push_str(&format!(" · 补充 {} 个依赖 Jar DTO", out.jar_classes));
        }
        if out.limit_hit {
            hint.push_str(" · 已达到检索上限，可能不完整");
        }
        if out.dto_search_failed {
            hint.push_str(" · DTO 检索异常，已尝试按文件名补全");
        }
        // 状态栏只显示数量，点一下仍是刷新，不额外占工具栏
        let mut text = format!("Apipost {}", out.apis.len());
        // 官方有更新提醒，这里只在用户配置了远端版本号且与当前不一致时提示，
        // 不主动联网查询，避免每次扫描都发请求。
        if let Some(latest) = host::setting_string("latestVersion") {
            let latest = latest.trim();
            if !latest.is_empty() && latest != env!("CARGO_PKG_VERSION") {
                text.push_str(&format!(" ↑{latest}"));
            }
        }
        host::set_status_item(
            "apipost-count",
            &openidea_plugin::StatusItem {
                text,
                tooltip: Some(hint.clone()),
                command: Some("refresh".into()),
            },
        );
        self.search_index = Some(Self::save_endpoint_cache(&root, &out.apis));
        self.cache = Some(Cached {
            root,
            apis: out.apis,
            classes: out.classes,
            constants: out.constants,
            hint,
        });
        Ok(())
    }

    /// 把接口及源码位置压成轻量缓存，供 Search Everywhere 和 .http 补全读取。
    /// 缓存按项目根分开，多个项目窗口同时打开时不会互相串接口。
    fn save_endpoint_cache(root: &str, apis: &[Api]) -> endpoint_search::SearchIndex {
        let index = endpoint_search::SearchIndex::from_apis(root, apis);
        let _ = host::storage::set(&endpoints_cache_key(root), &index.to_json().to_string());
        index
    }

    /// 读取手工接口列表；存储损坏时按空列表处理，不影响其他功能。
    fn load_manual(&mut self) {
        let Ok(Some(text)) = host::storage::get(KEY_MANUAL) else {
            return;
        };
        let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else {
            return;
        };
        self.manual = list
            .into_iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let folder = item
                    .get("folder")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false);
                Some(scan::ManualApi {
                    // 老版手工接口没有 id，用保留前缀的索引键迁移，不改旧数据顺序。
                    id: item
                        .get("id")
                        .and_then(|value| value.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("legacy-{index}")),
                    parent: item
                        .get("parent")
                        .and_then(|value| value.as_str())
                        .unwrap_or("0")
                        .to_string(),
                    folder,
                    sort: item
                        .get("sort")
                        .and_then(|value| value.as_u64())
                        .unwrap_or(index as u64 + 1),
                    name: item.get("name")?.as_str()?.to_string(),
                    method: item
                        .get("method")
                        .and_then(|v| v.as_str())
                        .unwrap_or("GET")
                        .to_string(),
                    path: item
                        .get("path")
                        .and_then(|value| value.as_str())
                        .unwrap_or("")
                        .to_string(),
                    description: item
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .collect();
        let ids: HashSet<String> = self
            .manual
            .iter()
            .filter(|entry| entry.folder)
            .map(|entry| entry.id.clone())
            .collect();
        for entry in &mut self.manual {
            if entry.parent == entry.id || (entry.parent != "0" && !ids.contains(&entry.parent)) {
                entry.parent = "0".into();
            }
        }
    }

    /// 保存手工接口列表。
    fn save_manual(&self) -> Result<(), Error> {
        let list: Vec<serde_json::Value> = self
            .manual
            .iter()
            .map(|api| {
                serde_json::json!({
                    "id": api.id,
                    "parent": api.parent,
                    "folder": api.folder,
                    "sort": api.sort,
                    "name": api.name,
                    "method": api.method,
                    "path": api.path,
                    "description": api.description,
                })
            })
            .collect();
        let text = serde_json::to_string(&list).map_err(|e| Error::Failed(e.to_string()))?;
        host::storage::set(KEY_MANUAL, &text)
    }

    /// 调试台目前用方法+路径定位手工接口，跨目录也不能出现同一组合。
    fn add_manual(&mut self, mut api: scan::ManualApi) {
        if let Some(existing) = self
            .manual
            .iter()
            .find(|entry| entry.is_api() && entry.method == api.method && entry.path == api.path)
        {
            api.id = existing.id.clone();
            api.sort = existing.sort;
            if let Some(entry) = self.manual.iter_mut().find(|entry| entry.id == api.id) {
                *entry = api;
            }
            return;
        }
        self.manual.push(api);
    }

    /// 保存调试页编辑的手动请求，使切换接口或重启后仍保留参数和 Body。
    fn save_manual_draft(&self, key: &str, draft: &debug::Draft) -> Result<(), Error> {
        let api = self.find_api(key).ok_or("手动接口不存在")?;
        if !api.file.is_empty() {
            return Err(Error::Invalid("只能保存手动接口".into()));
        }
        let storage_key = format!("apipost.manualDraft.{key}");
        host::storage::set(&storage_key, &draft.to_storage_json())
    }

    /// 上传手动接口时优先取调试台的请求草稿，以免文件上传后丢掉手填参数。
    fn manual_api_for_upload(&self, entry: &scan::ManualApi) -> Api {
        let mut api = entry.to_api();
        let key = view::manual_endpoint_key(&api);
        let classes = self
            .cache
            .as_ref()
            .map(|cached| cached.classes.clone())
            .unwrap_or_default();
        let draft = self.draft_for(&key, &api, &classes);
        api.params = draft.to_params();
        api.manual_draft = Some(draft);
        api
    }

    /// 新增手工接口的交互流程：依次问名称、方法、路径和说明。
    /// 命令和树工具栏按钮共用这一份，避免两处行为不一致。
    fn add_manual_flow(&mut self, parent: &str) -> Result<(), Error> {
        let Some(name) = host::input("接口名称", None)? else {
            return Ok(());
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(Error::Invalid("接口名称不能为空".into()));
        }
        let Some(method) = host::input("请求方法（GET/POST/…）", Some("GET"))? else {
            return Ok(());
        };
        let method = method.trim().to_ascii_uppercase();
        if !["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"].contains(&method.as_str())
        {
            return Err(Error::Invalid(format!("不支持的请求方法：{method}")));
        }
        let Some(path) = host::input("接口路径，例如 /api/manual/demo", None)? else {
            return Ok(());
        };
        let path = path.trim().to_string();
        if path.is_empty() {
            return Err(Error::Invalid("接口路径不能为空".into()));
        }
        let description = host::input("接口说明（可留空）", Some(""))?.unwrap_or_default();
        let id = self.next_manual_id()?;
        let sort = manual_view::next_sort(&self.manual, parent);
        self.add_manual(scan::ManualApi {
            id,
            parent: parent.into(),
            folder: false,
            sort,
            name,
            method,
            path,
            description,
        });
        self.save_manual()?;
        host::notify(NotificationLevel::Info, "Apipost", "已添加手工接口。");
        Ok(())
    }

    /// 用独立计数器分配稳定 id，避免重命名或路径变更使树节点丢失关联。
    fn next_manual_id(&self) -> Result<String, Error> {
        let current = host::storage::get(KEY_MANUAL_NEXT_ID)?
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let highest = self
            .manual
            .iter()
            .filter_map(|entry| entry.id.strip_prefix("local-")?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        let next = current.max(highest).saturating_add(1);
        host::storage::set(KEY_MANUAL_NEXT_ID, &next.to_string())?;
        Ok(format!("local-{next}"))
    }

    fn add_manual_folder_flow(&mut self, parent: &str) -> Result<(), Error> {
        let Some(name) = host::input("目录名称", None)? else {
            return Ok(());
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(Error::Invalid("目录名称不能为空".into()));
        }
        if self
            .manual
            .iter()
            .any(|entry| entry.folder && entry.parent == parent && entry.name == name)
        {
            return Err(Error::Invalid("同级目录名称已存在".into()));
        }
        let id = self.next_manual_id()?;
        let sort = manual_view::next_sort(&self.manual, parent);
        self.manual.push(scan::ManualApi {
            id,
            parent: parent.into(),
            folder: true,
            sort,
            name,
            method: String::new(),
            path: String::new(),
            description: String::new(),
        });
        self.save_manual()?;
        Ok(())
    }

    fn rename_manual_flow(&mut self, key: &str) -> Result<(), Error> {
        let id = manual_view::parse_key(key).ok_or("请选择手动接口或目录")?;
        let entry = self
            .manual
            .iter()
            .find(|entry| entry.id == id)
            .ok_or("节点不存在")?;
        let Some(name) = host::input("重命名", Some(&entry.name))? else {
            return Ok(());
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("名称不能为空".into()));
        }
        if entry.folder
            && self.manual.iter().any(|other| {
                other.folder && other.id != id && other.parent == entry.parent && other.name == name
            })
        {
            return Err(Error::Invalid("同级目录名称已存在".into()));
        }
        if let Some(entry) = self.manual.iter_mut().find(|entry| entry.id == id) {
            entry.name = name.into();
        }
        self.save_manual()?;
        Ok(())
    }

    fn remove_manual_flow(&mut self, key: &str) -> Result<(), Error> {
        let id = manual_view::parse_key(key).ok_or("请选择手动接口或目录")?;
        let entry = self
            .manual
            .iter()
            .find(|entry| entry.id == id)
            .ok_or("节点不存在")?;
        let mut ids = HashSet::from([id.to_string()]);
        loop {
            let before = ids.len();
            for child in &self.manual {
                if ids.contains(&child.parent) {
                    ids.insert(child.id.clone());
                }
            }
            if ids.len() == before {
                break;
            }
        }
        let count = self
            .manual
            .iter()
            .filter(|entry| ids.contains(&entry.id) && entry.is_api())
            .count();
        let message = if entry.folder {
            format!(
                "删除目录「{}」及其下 {count} 个接口？此操作无法撤销。",
                entry.name
            )
        } else {
            format!("删除手动接口「{}」？此操作无法撤销。", entry.name)
        };
        if !host::confirm("删除手动 APIs", &message)? {
            return Ok(());
        }
        for item in self
            .manual
            .iter()
            .filter(|entry| entry.is_api() && ids.contains(&entry.id))
        {
            let api_key = view::manual_endpoint_key(&item.to_api());
            let storage_key = format!("apipost.manualDraft.{api_key}");
            host::storage::delete(&storage_key)?;
        }
        self.manual.retain(|entry| !ids.contains(&entry.id));
        self.manual_selection = None;
        self.save_manual()?;
        Ok(())
    }

    /// 全部接口 = 扫描结果 + 手工接口。
    fn all_apis(&self) -> Vec<Api> {
        let mut apis = self
            .cache
            .as_ref()
            .map(|c| c.apis.clone())
            .unwrap_or_default();
        apis.extend(
            self.manual
                .iter()
                .filter(|entry| entry.is_api())
                .map(scan::ManualApi::to_api),
        );
        apis
    }

    /// 缓存命中就直接用，避免每次点按钮都全量扫描。
    fn ensure(&mut self, ctx: &Invocation) -> Result<&Cached, Error> {
        let project = ctx.project().ok_or("先打开一个项目")?;
        let root = project.root()?;
        let stale = self.cache.as_ref().is_none_or(|c| c.root != root);
        if stale {
            let project_changed = self
                .cache
                .as_ref()
                .is_some_and(|cached| cached.root != root);
            if project_changed {
                self.debug.clear_private_data();
                self.debug_key = None;
                self.manual_selection = None;
                self.debug.load_history();
            }
            self.debug.load_records(&project);
            self.debug_record = None;
            self.scan(ctx)?;
        }
        Ok(self.cache.as_ref().expect("just scanned"))
    }

    /// 按 key 找接口；没有 key 时返回全部。
    fn pick(&self, key: Option<&str>) -> Vec<Api> {
        let Some(cached) = &self.cache else {
            return Vec::new();
        };
        let Some(key) = key else {
            return cached.apis.clone();
        };
        if key.starts_with(endpoint_search::KEY_PREFIX) {
            return cached
                .apis
                .iter()
                .filter(|api| endpoint_search::api_id(api) == key)
                .cloned()
                .collect();
        }
        let manual: Vec<Api> = self
            .manual
            .iter()
            .filter(|entry| entry.is_api())
            .map(|entry| self.manual_api_for_upload(entry))
            .collect();
        if let Some((line, method, path)) = view::parse_endpoint_key(key) {
            return cached
                .apis
                .iter()
                .filter(|a| a.line == line && a.method == method && a.path == path)
                .cloned()
                .collect();
        }
        if let Some(id) = manual_view::parse_key(key) {
            let mut ids = HashSet::from([id.to_string()]);
            loop {
                let before = ids.len();
                for entry in &self.manual {
                    if ids.contains(&entry.parent) {
                        ids.insert(entry.id.clone());
                    }
                }
                if before == ids.len() {
                    break;
                }
            }
            return self
                .manual
                .iter()
                .filter(|entry| entry.is_api() && ids.contains(&entry.id))
                .map(|entry| self.manual_api_for_upload(entry))
                .collect();
        }
        if key == manual_view::ROOT {
            return manual;
        }
        if let Some(rest) = key.strip_prefix("manual:") {
            let Some((method, path)) = rest.split_once(' ') else {
                return Vec::new();
            };
            return manual
                .into_iter()
                .filter(|a| a.method == method && a.path == path)
                .collect();
        }
        if let Some(class) = key.strip_prefix("c:") {
            // 类 key 是 `类名|文件路径`，按两者一起过滤。
            let (name, file) = class.split_once('|').unwrap_or((class, ""));
            return cached
                .apis
                .iter()
                .filter(|a| a.class_name == name && (file.is_empty() || a.file.ends_with(file)))
                .cloned()
                .collect();
        }
        if let Some(pkg) = key.strip_prefix("p:") {
            // 包 key 是 `模块|包名`，两者都要匹配。
            let (module, name) = pkg.split_once('|').unwrap_or(("", pkg));
            let root = cached.root.clone();
            return cached
                .apis
                .iter()
                .filter(|a| {
                    let pkg_name = if a.package.is_empty() {
                        "(默认包)"
                    } else {
                        a.package.as_str()
                    };
                    pkg_name == name && view::module_of(&a.file, &root) == module
                })
                .cloned()
                .collect();
        }
        if let Some(module) = key.strip_prefix("m:") {
            let root = cached.root.clone();
            return cached
                .apis
                .iter()
                .filter(|a| view::module_of(&a.file, &root) == module)
                .cloned()
                .collect();
        }
        if let Some(file) = key.strip_prefix("f:") {
            return cached
                .apis
                .iter()
                .filter(|a| a.file == file)
                .cloned()
                .collect();
        }
        Vec::new()
    }

    /// 上传前确认项目和目录，缺什么就当场补，不把用户踢回设置页。
    /// 用户取消选择时返回 None，调用方安静退出。
    fn ensure_project(&self) -> Result<Option<(String, String)>, Error> {
        let mut project_id = host::storage::get(KEY_PROJECT)?.unwrap_or_default();
        if project_id.is_empty() {
            let picked = pick_project()?;
            if picked.is_empty() {
                return Ok(None);
            }
            project_id = picked;
        }
        let parent = host::setting_string("parentId").unwrap_or_default();
        let parent = if parent.trim().is_empty() {
            "0".to_string()
        } else {
            parent.trim().to_string()
        };
        Ok(Some((project_id, parent)))
    }

    fn upload(
        &mut self,
        ctx: &Invocation,
        key: Option<&str>,
        force_update: bool,
    ) -> Result<Option<String>, Error> {
        self.ensure(ctx)?;
        let apis = self.pick(key);
        if apis.is_empty() {
            return Err(Error::Invalid("选中的节点下没有接口".into()));
        }
        if !apipost::has_token() {
            return Err(Error::Failed(
                "还没有配置 Apipost Token，先执行「Apipost: 设置 Token」。".into(),
            ));
        }
        let Some((project_id, parent)) = self.ensure_project()? else {
            return Ok(None);
        };
        // 上传方式是「选择目录」时，接口不自动建目录，落到用户挑的云端目录下。
        let base_parent = match apipost::route_type() {
            apipost::RouteType::ChooseDir => match self.pick_cloud_dir(&project_id)? {
                Some(id) => id,
                None => return Ok(None),
            },
            _ => parent,
        };
        // 云端清单一次拉齐：既用来判重，也用来复用已有的同名目录。
        let remote = apipost::remote_entries(&project_id)?;
        // 先算计划再确认，避免用户点一次就把整批传上去
        let update = force_update || apipost::update_existing();
        let plan = apipost::plan_with_update(&apis, &remote, update);
        let text = format!("{}\n\n{}", plan.summary(), plan.detail());
        if !host::confirm("上传到 Apipost", &text)? {
            // 用户主动取消不是错误，返回错误会在视图里显示 "cancelled"。
            return Ok(None);
        }
        if plan.fresh.is_empty() && plan.updates.is_empty() {
            return Ok(Some(plan.summary()));
        }
        // 自动建目录：先传目录再传接口，接口的 parent_id 指向自己的目录。
        let (dirs, parents) = self.build_dirs(&plan.fresh, &base_parent, &remote);
        apipost::upload_folders(&project_id, &dirs)?;
        let classes = self
            .cache
            .as_ref()
            .map(|c| &c.classes)
            .cloned()
            .unwrap_or_default();
        let root = self.cache.as_ref().map(|cached| cached.root.clone());
        let msg = apipost::upload(
            &plan,
            &project_id,
            &base_parent,
            &parents,
            &classes,
            root.as_deref(),
        )?;
        host::notify(NotificationLevel::Info, "Apipost", &msg);
        Ok(None)
    }

    /// 让用户在云端项目已有的目录里挑一个；取消返回 None。
    fn pick_cloud_dir(&self, project_id: &str) -> Result<Option<String>, Error> {
        let list = apipost::folders(project_id)?;
        if list.is_empty() {
            return Ok(Some("0".to_string()));
        }
        let items: Vec<PickItem> = list
            .iter()
            .map(|f| PickItem {
                key: f.id.clone(),
                label: f.name.clone(),
                description: Some(f.parent.clone()),
            })
            .collect();
        let Some(id) = host::pick("选择云端目录", &items)? else {
            return Ok(None);
        };
        Ok(Some(id))
    }

    /// 按上传方式算出目录层级，返回要新建的目录和接口到目录 id 的映射。
    /// 目录 id 由路径哈希得到，重复上传同一个接口不会产生新目录。
    fn build_dirs(
        &self,
        apis: &[&Api],
        base_parent: &str,
        remote: &[apipost::RemoteEntry],
    ) -> (Vec<apipost::Folder>, HashMap<String, String>) {
        let root = self
            .cache
            .as_ref()
            .map(|c| c.root.clone())
            .unwrap_or_default();
        let route = apipost::route_type();
        // 云端已有目录：同名且同上级就复用它的 id，
        // 否则新建同名目录会被服务端判重，整批接口都会被挡下。
        let existing: Vec<(String, String, String)> = remote
            .iter()
            .filter(|e| e.target_type == "folder")
            .map(|e| (e.name.clone(), e.parent.clone(), e.id.clone()))
            .collect();
        let mut dirs: Vec<apipost::Folder> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut parents: HashMap<String, String> = HashMap::new();
        for api in apis {
            let mut chain: Vec<String> = Vec::new();
            if route == apipost::RouteType::ModuleClass {
                let module = view::module_of(&api.file, &root);
                // 根目录下没有模块名，官方也是只建类目录。
                if module != "(根目录)" {
                    chain.push(module);
                }
            }
            if route != apipost::RouteType::ChooseDir && !api.class_name.is_empty() {
                chain.push(api.class_name.clone());
            }
            let mut parent = base_parent.to_string();
            let mut path = String::new();
            for name in chain {
                if !path.is_empty() {
                    path.push('/');
                }
                path.push_str(&name);
                let reused = existing
                    .iter()
                    .find(|(n, p, _)| *n == name && *p == parent)
                    .map(|(_, _, id)| id.clone());
                let id = match reused {
                    Some(id) => id,
                    None => {
                        let id = apipost::folder_id(&path);
                        if seen.insert(path.clone()) {
                            dirs.push(apipost::Folder {
                                id: id.clone(),
                                name,
                                parent: parent.clone(),
                            });
                        }
                        id
                    }
                };
                parent = id;
            }
            parents.insert(format!("{} {}", api.method, api.path), parent);
        }
        (dirs, parents)
    }

    /// 生成 .http 并打开。写真实文件而不是虚拟标签页，是因为内置 HTTP Client
    /// 只会给磁盘上的 .http 文件挂运行按钮。
    fn open_http(&mut self, ctx: &Invocation, key: Option<&str>) -> Result<Option<String>, Error> {
        self.ensure(ctx)?;
        let apis = self.pick(key);
        if apis.is_empty() {
            return Err(Error::Invalid("选中的节点下没有接口".into()));
        }
        let classes = self
            .cache
            .as_ref()
            .map(|c| &c.classes)
            .cloned()
            .unwrap_or_default();
        let text = http_file::render_many(&apis, &classes, &http_file::default_host());

        let project = ctx.project().ok_or("先打开一个项目")?;
        let name = if apis.len() == 1 {
            format!("{}_{}", apis[0].class_name, apis[0].name)
        } else {
            apis.first()
                .map(|a| a.class_name.clone())
                .unwrap_or_else(|| "api".into())
        };
        let rel = format!(".apipost/{name}.http");
        // 内容没变就不重写：文件开着且有未保存修改时 write_file 会直接拒绝，
        // 而重复点“生成”是最常见的操作。
        let unchanged = project.read_file(&rel).is_ok_and(|old| old == text);
        if !unchanged {
            project.write_file(&rel, &text).map_err(|e| {
                Error::Failed(format!(
                    "写入 {rel} 失败（{e}）。如果这个文件正在编辑器里打开，先保存或关掉标签页。"
                ))
            })?;
        }
        let abs = format!("{}/{}", project.root()?.trim_end_matches('/'), rel);
        host::open_editor(&abs, None)?;
        Ok(Some(format!("已生成 {}（{} 个接口）", rel, apis.len())))
    }

    fn open_source(
        &mut self,
        ctx: &Invocation,
        key: Option<&str>,
    ) -> Result<Option<String>, Error> {
        self.ensure(ctx)?;
        let apis = self.pick(key);
        let Some(api) = apis.first() else {
            return Err(Error::Invalid("这个节点没有对应的源码位置".into()));
        };
        host::open_location(&api.file, api.line, api.column)?;
        Ok(None)
    }

    /// 导出 OpenAPI 3.0 或 Markdown 文档到 .apipost 目录并打开文件。
    fn export_docs(
        &mut self,
        ctx: &Invocation,
        key: Option<&str>,
        openapi: bool,
    ) -> Result<Option<String>, Error> {
        self.ensure(ctx)?;
        let apis = self.pick(key);
        if apis.is_empty() {
            return Err(Error::Invalid("选中的节点下没有接口".into()));
        }
        let classes = self
            .cache
            .as_ref()
            .map(|c| c.classes.clone())
            .unwrap_or_default();
        let base = http_file::default_host();
        let (rel, text) = if openapi {
            (
                ".apipost/openapi.json",
                export::openapi_json(&apis, &classes, &base),
            )
        } else {
            (".apipost/api.md", export::markdown(&apis, &classes, &base))
        };
        let project = ctx.project().ok_or("先打开一个项目")?;
        let unchanged = project.read_file(rel).is_ok_and(|old| old == text);
        if !unchanged {
            project.write_file(rel, &text).map_err(|e| {
                Error::Failed(format!(
                    "写入 {rel} 失败（{e}）。如果文件正在编辑器里打开，先保存或关掉标签页。"
                ))
            })?;
        }
        let abs = format!("{}/{}", project.root()?.trim_end_matches('/'), rel);
        host::open_editor(&abs, None)?;
        Ok(Some(format!("已导出 {}（{} 个接口）", rel, apis.len())))
    }

    /// 调试台主视图：选中接口时展示请求表单，否则展示可搜索的接口列表。
    fn render_debug(&mut self, ctx: &Invocation) -> Result<View, Error> {
        self.ensure(ctx)?;
        let Some(api) = self.debug_key.as_deref().and_then(|k| self.find_api(k)) else {
            let apis = self.all_apis();
            let hint = format!(
                "{} 个接口 · 选中后填写参数发送",
                debug_view::filter(&apis, &self.debug_query).len()
            );
            return Ok(debug_view::render(&apis, &self.debug_query, &hint));
        };
        let key = if api.file.is_empty() {
            view::manual_endpoint_key(&api)
        } else {
            view::endpoint_key(&api)
        };
        let title = if api.summary.is_empty() {
            api.name.clone()
        } else {
            api.summary.clone()
        };
        // 历史是当前接口的独立页，Back 先回历史列表，再回接口列表。
        if self.debug_history {
            let entries = self.debug.history(&key);
            if let Some(index) = self.debug_history_index {
                let Some(entry) = entries.get(index) else {
                    self.debug_history_index = None;
                    return Ok(debug_view::history_list(&entries));
                };
                return Ok(View::new(debug_view::history_detail(entry))
                    .button(Button::new("back", "返回历史").icon("back"))
                    .button(Button::new("history-restore", "回填请求").icon("back"))
                    .button(Button::new("history-copy", "复制响应").icon("copy"))
                    .status(&entry.summary()));
            }
            return Ok(debug_view::history_list(&entries));
        }
        let classes = self
            .cache
            .as_ref()
            .map(|c| c.classes.clone())
            .unwrap_or_default();
        let draft = self.draft_for(&key, &api, &classes);
        // 响应只展示当前接口最近一次发送结果；切换接口后自动回到请求页。
        let response = self
            .debug
            .last
            .as_ref()
            .filter(|(last_key, _)| last_key == &key)
            .map(|(_, ex)| ex);
        let body = if self.request_page == debug_view::RequestPage::Response {
            match response {
                Some(ex) => debug_view::response_page(ex, self.response_tab),
                None => {
                    openidea_plugin::views::Body::Message("还没有发送过请求，先点「发送」。".into())
                }
            }
        } else {
            debug_view::request_page(&api, &draft, self.request_page)
        };
        let mut view = View::new(body)
            .button(Button::new("back", "返回列表").icon("back"))
            .button(Button::new("edit-host", "Host").icon("web"))
            .button(
                Button::new("env", &format!("环境：{}", debug::selected_env_name())).icon("web"),
            )
            .button(Button::new("page:headers", "Header").icon("method"))
            .button(Button::new("page:query", "Query").icon("method"))
            .button(Button::new("page:path", "Path").icon("method"))
            .button(Button::new("page:body", "Body").icon("file"))
            .button(Button::new("page:cookies", "Cookie").icon("method"))
            .button(Button::new("page:response", "Response").icon("info"))
            .button(Button::new("send", "发送").icon("run"));
        // Body 模式与 raw 子类型单独放在 Body 页，避免所有页面都堆一排按钮。
        if self.request_page == debug_view::RequestPage::Body {
            view = view
                .button(Button::new("body:none", "none").icon("file"))
                .button(Button::new("body:form", "form-data").icon("file"))
                .button(Button::new("body:urlencoded", "urlencoded").icon("file"))
                .button(Button::new("body:raw", "raw").icon("file"));
            if draft.body_mode == debug::BodyMode::Raw {
                view = view
                    .button(Button::new("raw:json", "JSON").icon("file"))
                    .button(Button::new("raw:xml", "XML").icon("file"))
                    .button(Button::new("raw:html", "HTML").icon("file"))
                    .button(Button::new("raw:text", "Text").icon("file"));
            }
            if draft.body_mode == debug::BodyMode::FormData {
                view = view.button(Button::new("select-file", "选择文件").icon("file"));
            }
        }
        if self.request_page == debug_view::RequestPage::Response {
            view = view
                .button(Button::new("resp:pretty", "Pretty").icon("file"))
                .button(Button::new("resp:raw", "Raw").icon("file"))
                .button(Button::new("resp:preview", "Preview").icon("web"))
                .button(Button::new("resp:headers", "Headers").icon("method"))
                .button(Button::new("resp:cookies", "Cookie").icon("method"))
                .button(Button::new("copy", "复制响应").icon("copy"))
                .button(Button::new("save", "下载").icon("download"));
        }
        Ok(view
            .button(Button::new("save-record", "保存记录").icon("save"))
            .button(Button::new("history", "发送历史").icon("history"))
            .button(Button::new("save-request", "保存请求").icon("save"))
            .status(&format!(
                "{} {} {} · 环境：{} · {}",
                api.method,
                api.path,
                title,
                debug::selected_env_name(),
                request_page_name(self.request_page)
            )))
    }

    /// 「记录」标签页：点条目看请求/响应详情，可复制响应。
    fn handle_records(&mut self, event: ViewEvent, _ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Activate(key) => {
                let records = self.debug.all_records();
                let index = records
                    .iter()
                    .position(|r| format!("rec:{}:{}", r.key, r.status) == key);
                self.debug_record = index;
                host::refresh_view(RECORDS_VIEW);
            }
            ViewEvent::Button(id) => match id.as_str() {
                "refresh" => host::refresh_view(RECORDS_VIEW),
                "back" => {
                    self.debug_record = None;
                    host::refresh_view(RECORDS_VIEW);
                }
                "copy" => {
                    if let Some(index) = self.debug_record {
                        if let Some(record) = self.debug.all_records().get(index) {
                            host::copy_to_clipboard(&record.response)?;
                            host::notify(NotificationLevel::Info, "Apipost", "响应已复制。");
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }

    /// 手动 APIs 有独立树和选择状态，避免自动接口树的按钮误操作手动数据。
    fn handle_manual(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match event {
            ViewEvent::Select(key) => {
                self.manual_selection = Some(key);
            }
            ViewEvent::Activate(key) => {
                self.manual_selection = Some(key.clone());
                if let Some(id) = manual_view::parse_key(&key) {
                    if let Some(api) = self
                        .manual
                        .iter()
                        .find(|entry| entry.id == id && entry.is_api())
                    {
                        self.debug_key = Some(view::manual_endpoint_key(&api.to_api()));
                        self.request_page = debug_view::RequestPage::Query;
                        self.debug_history = false;
                        host::reveal_view(debug_view::VIEW)?;
                        host::refresh_view(debug_view::VIEW);
                    }
                }
            }
            ViewEvent::Button(id) => match id.as_str() {
                "add-manual" => {
                    let parent =
                        manual_view::parent_of_arg(self.manual_selection.as_deref(), &self.manual);
                    self.add_manual_flow(&parent)?;
                }
                "add-manual-folder" => {
                    let parent =
                        manual_view::parent_of_arg(self.manual_selection.as_deref(), &self.manual);
                    self.add_manual_folder_flow(&parent)?;
                }
                "expand-all" => {
                    self.manual_collapsed.clear();
                    host::refresh_view(manual_view::VIEW);
                }
                "collapse-all" => {
                    self.manual_collapsed = manual_view::container_keys(&self.manual);
                    host::refresh_view(manual_view::VIEW);
                }
                "upload" => {
                    let key = self
                        .manual_selection
                        .clone()
                        .unwrap_or_else(|| manual_view::ROOT.into());
                    self.upload(ctx, Some(&key), false)?;
                }
                "pull" => {
                    self.pull_cloud(ctx)?;
                }
                "upload-settings" => host::open_settings(Some("upload"))?,
                "settings" => host::open_settings(None)?,
                _ => {}
            },
            ViewEvent::Expand(key) => {
                self.manual_collapsed.remove(&key);
                host::refresh_view(manual_view::VIEW);
            }
            ViewEvent::Collapse(key) => {
                self.manual_collapsed.insert(key);
                host::refresh_view(manual_view::VIEW);
            }
            _ => {}
        }
        Ok(())
    }

    /// 自动/手动两个 Web 页共用一套状态，只有树和选中项不同。
    fn web_state(&mut self, view_id: &str, ctx: &Invocation) -> serde_json::Value {
        let mode = if view_id == web_view::MANUAL_VIEW {
            "manual"
        } else {
            "auto"
        };
        let mut error = None;
        if let Err(err) = self.ensure(ctx) {
            error = Some(err.to_string());
        }
        let (tree, total, hint) = if mode == "manual" {
            let (nodes, total) = web_view::manual_tree(&self.manual, &self.manual_collapsed);
            let label = host::storage::get(KEY_PROJECT_LABEL)
                .ok()
                .flatten()
                .unwrap_or_default();
            let hint = if label.is_empty() {
                "本地项目 · 手动 API，可上传到云端".to_string()
            } else {
                format!("当前团队/项目：{label} · 手动 API")
            };
            (nodes, total, hint)
        } else {
            let apis = self
                .cache
                .as_ref()
                .map(|cached| cached.apis.clone())
                .unwrap_or_default();
            let root = self
                .cache
                .as_ref()
                .map(|cached| cached.root.clone())
                .unwrap_or_default();
            let (nodes, total) = web_view::auto_tree(&apis, &root, &self.collapsed);
            let hint = self
                .cache
                .as_ref()
                .map(|cached| cached.hint.clone())
                .unwrap_or_default();
            (nodes, total, hint)
        };
        let selected = if mode == "manual" {
            self.manual_selection.clone()
        } else {
            self.auto_selection.clone()
        };
        let selected_kind = selected
            .as_deref()
            .and_then(|key| {
                tree.iter()
                    .find(|node| node.get("key").and_then(serde_json::Value::as_str) == Some(key))
                    .and_then(|node| node.get("kind"))
                    .and_then(serde_json::Value::as_str)
            })
            .unwrap_or("none")
            .to_string();
        let api_key = if selected_kind == "api" {
            tree.iter()
                .find(|node| {
                    node.get("key").and_then(serde_json::Value::as_str) == selected.as_deref()
                })
                .and_then(|node| node.get("apiKey"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        } else {
            None
        };
        let api = api_key.as_deref().and_then(|key| self.find_api(key));
        let classes = self
            .cache
            .as_ref()
            .map(|cached| cached.classes.clone())
            .unwrap_or_default();
        let (draft, response) = match (&api, &api_key) {
            (Some(api), Some(key)) => {
                let draft = self.draft_for(key, api, &classes);
                let response = self
                    .debug
                    .last
                    .as_ref()
                    .filter(|(last_key, _)| last_key == key)
                    .map(|(_, exchange)| web_view::response_json(exchange));
                (Some(web_view::draft_json(&draft)), response)
            }
            _ => (None, None),
        };
        let model = api.as_ref().map(|api| web_view::model_json(api, &classes));
        let active_tab = if mode == "auto" && api.is_some() {
            self.next_web_tab.take()
        } else {
            None
        };
        let (env, envs) = web_view::environment_json();
        let project = host::storage::get(KEY_PROJECT_LABEL)
            .ok()
            .flatten()
            .unwrap_or_default();
        serde_json::json!({
            "type": "state",
            "mode": mode,
            "tree": tree,
            "total": total,
            "selected": selected,
            "selectedKind": selected_kind,
            "apiKey": api_key,
            "api": api.as_ref().map(|api| web_view::api_json(api, api_key.as_deref().unwrap_or_default())),
            "draft": draft,
            "model": model,
            "activeTab": active_tab,
            "response": response,
            "historyCount": api_key
                .as_deref()
                .map(|key| self.debug.history(key).len())
                .unwrap_or(0),
            "env": env,
            "envs": envs,
            "project": project,
            "hint": hint,
            "error": error,
        })
    }

    fn post_web_state(&mut self, view_id: &str, ctx: &Invocation) -> Result<(), Error> {
        let state = self.web_state(view_id, ctx);
        host::post_view_message(view_id, &state.to_string())
    }

    fn post_web_payload(&self, view_id: &str, payload: serde_json::Value) -> Result<(), Error> {
        host::post_view_message(view_id, &payload.to_string())
    }

    /// Web 页发来的所有操作都从这里进入，异常统一回成页面内 toast。
    fn handle_web_message(
        &mut self,
        view_id: &str,
        text: &str,
        ctx: &Invocation,
    ) -> Result<(), Error> {
        let request: serde_json::Value = serde_json::from_str(text)
            .map_err(|err| Error::Invalid(format!("页面消息格式错误：{err}")))?;
        let op = request
            .get("op")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        match op {
            "ready" | "refresh" => {
                if op == "refresh" {
                    self.scan(ctx)?;
                }
                self.post_web_state(view_id, ctx)?;
            }
            "select" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if view_id == web_view::MANUAL_VIEW {
                    self.manual_selection = Some(key.clone());
                    self.debug_key = manual_view::parse_key(&key)
                        .and_then(|id| {
                            self.manual
                                .iter()
                                .find(|entry| entry.id == id && entry.is_api())
                        })
                        .map(|entry| view::manual_endpoint_key(&entry.to_api()));
                } else {
                    self.auto_selection = Some(key.clone());
                    self.debug_key = key.starts_with("e:").then_some(key);
                }
                self.debug_history = false;
                self.debug_history_index = None;
                self.post_web_state(view_id, ctx)?;
            }
            "draft" => {
                let Some(key) = request.get("key").and_then(serde_json::Value::as_str) else {
                    return Ok(());
                };
                if let Some(draft) = web_view::parse_draft(request.get("draft")) {
                    self.debug.remember(key, draft);
                }
            }
            "send" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.debug_key.clone())
                    .ok_or("先选择一个接口")?;
                let api = self.find_api(&key).ok_or("接口已失效，刷新后重试")?;
                let draft = web_view::parse_draft(request.get("draft")).unwrap_or_else(|| {
                    let classes = self
                        .cache
                        .as_ref()
                        .map(|cached| cached.classes.clone())
                        .unwrap_or_default();
                    self.draft_for(&key, &api, &classes)
                });
                self.debug.remember(&key, draft.clone());
                let project = ctx.project();
                let exchange = self.debug.send(&key, &api, &draft, project.as_ref())?;
                if api.file.is_empty() {
                    self.save_manual_draft(&key, &draft)?;
                }
                host::notify(
                    NotificationLevel::Info,
                    "Apipost",
                    &format!("HTTP {} · {} B", exchange.status, exchange.body.len()),
                );
                self.post_web_state(view_id, ctx)?;
            }
            "history" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let entries = web_view::history_json(&self.debug.history(key));
                self.post_web_payload(
                    view_id,
                    serde_json::json!({
                        "type": "history",
                        "key": key,
                        "entries": entries,
                    }),
                )?;
            }
            "restoreHistory" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let index = request
                    .get("index")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as usize;
                if self.debug.restore_history(key, index) {
                    self.post_web_state(view_id, ctx)?;
                }
            }
            "upload" => {
                let key = request.get("key").and_then(serde_json::Value::as_str);
                if let Some(message) = self.upload(ctx, key, false)? {
                    self.post_web_payload(
                        view_id,
                        serde_json::json!({"type": "toast", "message": message}),
                    )?;
                }
            }
            "uploadUpdate" => {
                let key = request.get("key").and_then(serde_json::Value::as_str);
                if let Some(message) = self.upload(ctx, key, true)? {
                    self.post_web_payload(
                        view_id,
                        serde_json::json!({"type": "toast", "message": message}),
                    )?;
                }
            }
            "openHttp" => {
                let key = request.get("key").and_then(serde_json::Value::as_str);
                if let Some(message) = self.open_http(ctx, key)? {
                    self.post_web_payload(
                        view_id,
                        serde_json::json!({"type": "toast", "message": message}),
                    )?;
                }
            }
            "exportOpenApi" | "exportMarkdown" => {
                let key = request.get("key").and_then(serde_json::Value::as_str);
                if let Some(message) = self.export_docs(ctx, key, op == "exportOpenApi")? {
                    self.post_web_payload(
                        view_id,
                        serde_json::json!({"type": "toast", "message": message}),
                    )?;
                }
            }
            "openSource" => {
                let key = request.get("key").and_then(serde_json::Value::as_str);
                self.open_source(ctx, key)?;
            }
            "copyUrl" | "copyPath" | "copyAllPaths" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("先选择一个接口")?;
                let api = self.find_api(key).ok_or("接口已失效，刷新后重试")?;
                let message = self.copy_api_urls(key, &api, op)?;
                self.post_web_payload(
                    view_id,
                    serde_json::json!({
                        "type": "toast",
                        "message": message,
                    }),
                )?;
            }
            "copyResponse" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                if let Some((last_key, exchange)) = &self.debug.last {
                    if last_key == key {
                        host::copy_to_clipboard(&exchange.pretty_body())?;
                        self.post_web_payload(
                            view_id,
                            serde_json::json!({
                                "type": "toast",
                                "message": "响应体已复制。",
                            }),
                        )?;
                    }
                }
            }
            "downloadResponse" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                if let Some((last_key, exchange)) = &self.debug.last {
                    if last_key == key {
                        let exchange = exchange.clone();
                        let project = ctx.project().ok_or("先打开一个项目")?;
                        if debug_view::save_body(&exchange, &project)? {
                            self.post_web_payload(
                                view_id,
                                serde_json::json!({
                                    "type": "toast",
                                    "message": "响应已保存。",
                                }),
                            )?;
                        }
                    }
                }
            }
            "selectFile" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("先选择一个接口")?;
                let row = request
                    .get("row")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32;
                let api = self.find_api(key).ok_or("接口已失效，刷新后重试")?;
                let classes = self
                    .cache
                    .as_ref()
                    .map(|cached| cached.classes.clone())
                    .unwrap_or_default();
                let mut draft = web_view::parse_draft(request.get("draft"))
                    .unwrap_or_else(|| self.draft_for(key, &api, &classes));
                let dialog = openidea_plugin::FileDialog {
                    save: false,
                    name: None,
                    filters: Vec::new(),
                };
                if let Some(path) = host::pick_file("选择要上传的文件", &dialog)? {
                    if debug_view::set_file(debug_view::RequestPage::Body, row, &path, &mut draft) {
                        self.debug.remember(key, draft);
                        self.post_web_state(view_id, ctx)?;
                    } else {
                        return Err(Error::Invalid(
                            "当前行不是文件参数，请把类型改为 file".into(),
                        ));
                    }
                }
            }
            "saveRequest" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.debug_key.clone())
                    .ok_or("先选择一个接口")?;
                let api = self.find_api(&key).ok_or("接口已失效，刷新后重试")?;
                let classes = self
                    .cache
                    .as_ref()
                    .map(|cached| cached.classes.clone())
                    .unwrap_or_default();
                let draft = web_view::parse_draft(request.get("draft"))
                    .unwrap_or_else(|| self.draft_for(&key, &api, &classes));
                self.debug.remember(&key, draft.clone());
                let message = if api.file.is_empty() {
                    self.save_manual_draft(&key, &draft)?;
                    "手动接口请求已保存。"
                } else {
                    let exchange = self
                        .debug
                        .last
                        .as_ref()
                        .filter(|(last_key, _)| last_key == &key)
                        .map(|(_, exchange)| exchange.clone())
                        .unwrap_or_else(|| debug::Exchange {
                            method: api.method.clone(),
                            url: api.path.clone(),
                            status: 0,
                            headers: Vec::new(),
                            body: String::new(),
                            bytes: Vec::new(),
                        });
                    self.debug.save_record(&key, &api, &draft, &exchange)?;
                    let project = ctx.project().ok_or("先打开一个项目")?;
                    self.debug.write_records(&project)?;
                    "当前请求已保存到 .apipost/records.json。"
                };
                self.post_web_payload(
                    view_id,
                    serde_json::json!({"type": "toast", "message": message}),
                )?;
            }
            "saveRecord" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.debug_key.clone())
                    .ok_or("先选择一个接口")?;
                // 保存记录必须有真实响应，避免把空响应写成看似成功的记录。
                let Some((last_key, exchange)) = self.debug.last.clone() else {
                    self.post_web_payload(
                        view_id,
                        serde_json::json!({
                            "type": "toast",
                            "message": "先发送一次请求再保存记录。",
                        }),
                    )?;
                    return Ok(());
                };
                if last_key != key {
                    self.post_web_payload(
                        view_id,
                        serde_json::json!({
                            "type": "toast",
                            "message": "先发送一次请求再保存记录。",
                        }),
                    )?;
                    return Ok(());
                }
                let api = self.find_api(&key).ok_or("接口已失效，刷新后重试")?;
                let classes = self
                    .cache
                    .as_ref()
                    .map(|cached| cached.classes.clone())
                    .unwrap_or_default();
                let draft = web_view::parse_draft(request.get("draft"))
                    .unwrap_or_else(|| self.draft_for(&key, &api, &classes));
                self.debug.remember(&key, draft.clone());
                self.debug.save_record(&key, &api, &draft, &exchange)?;
                let project = ctx.project().ok_or("先打开一个项目")?;
                self.debug.write_records(&project)?;
                self.post_web_payload(
                    view_id,
                    serde_json::json!({
                        "type": "toast",
                        "message": "当前请求和响应已保存到 .apipost/records.json。",
                    }),
                )?;
            }
            "setEnv" => {
                let name = request
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(debug::DEFAULT_ENV);
                debug::set_selected_env(name)?;
                self.post_web_state(view_id, ctx)?;
            }
            "addManual" | "addManualFolder" => {
                let selected = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.manual_selection.clone())
                    .unwrap_or_else(|| manual_view::ROOT.into());
                let parent = manual_view::parent_of_arg(Some(&selected), &self.manual);
                if op == "addManual" {
                    self.add_manual_flow(&parent)?;
                } else {
                    self.add_manual_folder_flow(&parent)?;
                }
                host::reveal_view(manual_view::VIEW)?;
                self.post_web_state(view_id, ctx)?;
            }
            "renameManual" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("请选择手动接口或目录")?;
                self.rename_manual_flow(key)?;
                self.post_web_state(view_id, ctx)?;
            }
            "removeManual" => {
                let key = request
                    .get("key")
                    .and_then(serde_json::Value::as_str)
                    .ok_or("请选择手动接口或目录")?;
                self.remove_manual_flow(key)?;
                self.post_web_state(view_id, ctx)?;
            }
            "share" => {
                let Some((project_id, _)) = self.ensure_project()? else {
                    return Ok(());
                };
                let url = apipost::share_link(&project_id)?;
                host::copy_to_clipboard(&url)?;
                host::open_url(&url)?;
                self.post_web_payload(
                    view_id,
                    serde_json::json!({
                        "type": "toast",
                        "message": format!("分享链接已复制并打开：{url}"),
                    }),
                )?;
            }
            "pull" => {
                if let Some(message) = self.pull_cloud(ctx)? {
                    self.post_web_payload(
                        view_id,
                        serde_json::json!({"type": "toast", "message": message}),
                    )?;
                }
            }
            "settings" => {
                let page = request.get("page").and_then(serde_json::Value::as_str);
                host::open_settings(page)?;
            }
            "permissions" => host::open_permissions()?,
            _ => return Err(Error::Invalid(format!("不支持的页面操作：{op}"))),
        }
        Ok(())
    }

    fn handle_debug(&mut self, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if let Some(row) = event.table_select() {
            self.debug_table_row = Some(row);
        }
        match event {
            ViewEvent::Activate(key) => {
                // 历史条目用 hist:<index> 编码，选中后留在历史详情页。
                if let Some(index) = key
                    .strip_prefix("hist:")
                    .and_then(|value| value.parse::<usize>().ok())
                {
                    self.debug_history_index = Some(index);
                } else {
                    let page = self
                        .find_api(&key)
                        .map(|api| debug_view::RequestPage::initial(&api));
                    self.debug_key = Some(key);
                    self.request_page = page.unwrap_or_default();
                    self.response_tab = debug_view::ResponseTab::Pretty;
                    self.debug_history = false;
                    self.debug_history_index = None;
                    self.debug_table_row = None;
                }
                host::refresh_view(debug_view::VIEW);
            }
            // 选中只驱动详情页（宿主要求时自动询问），不切换主体，
            // 否则返回列表后会被重新选中再次跳进表单。
            ViewEvent::Select(_) => {}
            ViewEvent::Button(id) => match id.as_str() {
                "refresh" => {
                    self.scan(ctx)?;
                    host::refresh_view(debug_view::VIEW);
                }
                "search" => {
                    if let Some(q) =
                        host::input("搜索接口（名称、路径或注释）", Some(&self.debug_query))?
                    {
                        self.debug_query = q;
                        host::refresh_view(debug_view::VIEW);
                    }
                }
                "back" => {
                    if self.debug_history {
                        if self.debug_history_index.take().is_none() {
                            self.debug_history = false;
                        }
                    } else {
                        self.debug_key = None;
                    }
                    host::refresh_view(debug_view::VIEW);
                }
                "send" => self.send_debug(ctx)?,
                "edit-host" => {
                    let Some(api_key) = self.debug_key.clone() else {
                        return Ok(());
                    };
                    let Some(api) = self.find_api(&api_key) else {
                        return Ok(());
                    };
                    let classes = self
                        .cache
                        .as_ref()
                        .map(|c| c.classes.clone())
                        .unwrap_or_default();
                    let mut draft = self.draft_for(&api_key, &api, &classes);
                    if let Some(host_url) = host::input("调试 Host", Some(&draft.host))? {
                        draft.host = host_url;
                        self.debug.remember(&api_key, draft);
                        host::refresh_view(debug_view::VIEW);
                    }
                }
                "env" => {
                    pick_debug_env()?;
                    host::refresh_view(debug_view::VIEW);
                }
                page if debug_view::RequestPage::from_button(page).is_some() => {
                    self.request_page = debug_view::RequestPage::from_button(page).unwrap();
                    host::refresh_view(debug_view::VIEW);
                }
                raw if debug::RawKind::from_button(raw).is_some() => {
                    let Some(api_key) = self.debug_key.clone() else {
                        return Ok(());
                    };
                    let Some(api) = self.find_api(&api_key) else {
                        return Ok(());
                    };
                    let classes = self
                        .cache
                        .as_ref()
                        .map(|c| c.classes.clone())
                        .unwrap_or_default();
                    let mut draft = self.draft_for(&api_key, &api, &classes);
                    draft.raw_kind = debug::RawKind::from_button(raw).unwrap();
                    self.debug.remember(&api_key, draft);
                    host::refresh_view(debug_view::VIEW);
                }
                body if debug::BodyMode::from_button(body).is_some() => {
                    let Some(api_key) = self.debug_key.clone() else {
                        return Ok(());
                    };
                    let Some(api) = self.find_api(&api_key) else {
                        return Ok(());
                    };
                    let classes = self
                        .cache
                        .as_ref()
                        .map(|c| c.classes.clone())
                        .unwrap_or_default();
                    let mut draft = self.draft_for(&api_key, &api, &classes);
                    draft.body_mode = debug::BodyMode::from_button(body).unwrap();
                    self.debug.remember(&api_key, draft);
                    self.request_page = debug_view::RequestPage::Body;
                    host::refresh_view(debug_view::VIEW);
                }
                resp if debug_view::ResponseTab::from_button(resp).is_some() => {
                    self.response_tab = debug_view::ResponseTab::from_button(resp).unwrap();
                    self.request_page = debug_view::RequestPage::Response;
                    host::refresh_view(debug_view::VIEW);
                }
                "select-file" => {
                    let Some(api_key) = self.debug_key.clone() else {
                        return Ok(());
                    };
                    let Some(api) = self.find_api(&api_key) else {
                        return Ok(());
                    };
                    let Some(row) = self.debug_table_row else {
                        host::notify(
                            NotificationLevel::Warning,
                            "Apipost",
                            "先在表单里选中一行文件参数。",
                        );
                        return Ok(());
                    };
                    let classes = self
                        .cache
                        .as_ref()
                        .map(|c| c.classes.clone())
                        .unwrap_or_default();
                    let mut draft = self.draft_for(&api_key, &api, &classes);
                    if debug_view::selected_file_row(debug_view::RequestPage::Body, row, &draft)
                        .is_none()
                    {
                        host::notify(
                            NotificationLevel::Warning,
                            "Apipost",
                            "当前行不是文件参数，请把类型改为 file。",
                        );
                        return Ok(());
                    }
                    let dialog = openidea_plugin::FileDialog {
                        save: false,
                        name: None,
                        filters: Vec::new(),
                    };
                    if let Some(path) = host::pick_file("选择要上传的文件", &dialog)? {
                        debug_view::set_file(debug_view::RequestPage::Body, row, &path, &mut draft);
                        self.debug.remember(&api_key, draft);
                        host::refresh_view(debug_view::VIEW);
                    }
                }
                "copy" => {
                    if let Some((last_key, ex)) = &self.debug.last {
                        if Some(last_key.as_str()) == self.debug_key.as_deref() {
                            debug_view::copy_body(&ex.pretty_body())?;
                            host::notify(NotificationLevel::Info, "Apipost", "响应体已复制。");
                        }
                    }
                }
                "save" => {
                    if let Some((last_key, ex)) = &self.debug.last {
                        if Some(last_key.as_str()) == self.debug_key.as_deref() {
                            let ex = ex.clone();
                            let project = ctx.project().ok_or("先打开一个项目")?;
                            if debug_view::save_body(&ex, &project)? {
                                host::notify(NotificationLevel::Info, "Apipost", "响应已保存。");
                            }
                        }
                    }
                }
                "history" => {
                    self.debug_history = true;
                    self.debug_history_index = None;
                    host::refresh_view(debug_view::VIEW);
                }
                "history-restore" => {
                    let Some(api_key) = self.debug_key.clone() else {
                        return Ok(());
                    };
                    let Some(index) = self.debug_history_index else {
                        return Ok(());
                    };
                    if self.debug.restore_history(&api_key, index) {
                        let page = self
                            .find_api(&api_key)
                            .map(|api| debug_view::RequestPage::initial(&api));
                        self.debug_history = false;
                        self.debug_history_index = None;
                        self.request_page = page.unwrap_or_default();
                        self.response_tab = debug_view::ResponseTab::Pretty;
                        host::refresh_view(debug_view::VIEW);
                    }
                }
                "history-copy" => {
                    let Some(api_key) = self.debug_key.clone() else {
                        return Ok(());
                    };
                    let Some(index) = self.debug_history_index else {
                        return Ok(());
                    };
                    if let Some(entry) = self.debug.history(&api_key).get(index) {
                        host::copy_to_clipboard(&entry.response)?;
                        host::notify(NotificationLevel::Info, "Apipost", "历史响应已复制。");
                    }
                }
                "save-record" => {
                    let Some((last_key, ex)) = self.debug.last.clone() else {
                        host::notify(
                            NotificationLevel::Warning,
                            "Apipost",
                            "先发送一次请求再保存记录。",
                        );
                        return Ok(());
                    };
                    if Some(last_key.as_str()) != self.debug_key.as_deref() {
                        host::notify(
                            NotificationLevel::Warning,
                            "Apipost",
                            "先发送一次请求再保存记录。",
                        );
                        return Ok(());
                    }
                    let Some(api) = self.find_api(&last_key) else {
                        return Ok(());
                    };
                    let classes = self
                        .cache
                        .as_ref()
                        .map(|c| c.classes.clone())
                        .unwrap_or_default();
                    let draft = self.draft_for(&last_key, &api, &classes);
                    self.debug.save_record(&last_key, &api, &draft, &ex)?;
                    let project = ctx.project().ok_or("先打开一个项目")?;
                    self.debug.write_records(&project)?;
                    host::notify(
                        NotificationLevel::Info,
                        "Apipost",
                        "请求/响应记录已保存到 .apipost/records.json。",
                    );
                }
                "save-request" => {
                    let Some(api_key) = self.debug_key.clone() else {
                        return Ok(());
                    };
                    let Some(api) = self.find_api(&api_key) else {
                        return Ok(());
                    };
                    let classes = self
                        .cache
                        .as_ref()
                        .map(|c| c.classes.clone())
                        .unwrap_or_default();
                    let draft = self.draft_for(&api_key, &api, &classes);
                    if api.file.is_empty() {
                        self.save_manual_draft(&api_key, &draft)?;
                        host::notify(NotificationLevel::Info, "Apipost", "手动接口请求已保存。");
                        return Ok(());
                    }
                    let ex = self
                        .debug
                        .last
                        .as_ref()
                        .filter(|(last_key, _)| last_key == &api_key)
                        .map(|(_, ex)| ex.clone())
                        .unwrap_or_else(|| debug::Exchange {
                            method: api.method.clone(),
                            url: api.path.clone(),
                            status: 0,
                            headers: Vec::new(),
                            body: String::new(),
                            bytes: Vec::new(),
                        });
                    self.debug.save_record(&api_key, &api, &draft, &ex)?;
                    let project = ctx.project().ok_or("先打开一个项目")?;
                    self.debug.write_records(&project)?;
                    host::notify(NotificationLevel::Info, "Apipost", "当前请求已保存。");
                }
                _ => {}
            },
            ViewEvent::Field(key, value) => {
                let Some(api_key) = self.debug_key.clone() else {
                    return Ok(());
                };
                let Some(api) = self.find_api(&api_key) else {
                    return Ok(());
                };
                let classes = self
                    .cache
                    .as_ref()
                    .map(|c| c.classes.clone())
                    .unwrap_or_default();
                let mut draft = self.draft_for(&api_key, &api, &classes);
                if debug_view::apply_event(&ViewEvent::Field(key, value), &mut draft) {
                    self.debug.remember(&api_key, draft);
                    // 表单输入不整页刷新，否则光标会跳；发送时再取最新草稿
                }
            }
            ViewEvent::Cell { row, column, value } => {
                let Some(api_key) = self.debug_key.clone() else {
                    return Ok(());
                };
                let Some(api) = self.find_api(&api_key) else {
                    return Ok(());
                };
                let classes = self
                    .cache
                    .as_ref()
                    .map(|c| c.classes.clone())
                    .unwrap_or_default();
                let mut draft = self.draft_for(&api_key, &api, &classes);
                if debug_view::apply_cell(self.request_page, row, column, &value, &mut draft) {
                    self.debug.remember(&api_key, draft);
                }
            }
            ViewEvent::InsertRow(before) => {
                let Some(api_key) = self.debug_key.clone() else {
                    return Ok(());
                };
                let Some(api) = self.find_api(&api_key) else {
                    return Ok(());
                };
                let classes = self
                    .cache
                    .as_ref()
                    .map(|c| c.classes.clone())
                    .unwrap_or_default();
                let mut draft = self.draft_for(&api_key, &api, &classes);
                if debug_view::insert_row(self.request_page, before, &mut draft) {
                    self.debug.remember(&api_key, draft);
                    host::refresh_view(debug_view::VIEW);
                }
            }
            ViewEvent::DeleteRows(rows) => {
                let Some(api_key) = self.debug_key.clone() else {
                    return Ok(());
                };
                let Some(api) = self.find_api(&api_key) else {
                    return Ok(());
                };
                let classes = self
                    .cache
                    .as_ref()
                    .map(|c| c.classes.clone())
                    .unwrap_or_default();
                let mut draft = self.draft_for(&api_key, &api, &classes);
                if debug_view::delete_rows(self.request_page, &rows, &mut draft) {
                    self.debug.remember(&api_key, draft);
                    host::refresh_view(debug_view::VIEW);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn send_debug(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let Some(key) = self.debug_key.clone() else {
            return Err(Error::Invalid("先选择一个接口".into()));
        };
        let Some(api) = self.find_api(&key) else {
            return Err(Error::Invalid("接口已失效，刷新后重试".into()));
        };
        let classes = self
            .cache
            .as_ref()
            .map(|c| c.classes.clone())
            .unwrap_or_default();
        let draft = self.draft_for(&key, &api, &classes);
        let project = ctx.project();
        match self.debug.send(&key, &api, &draft, project.as_ref()) {
            Ok(ex) => {
                if api.file.is_empty() {
                    self.save_manual_draft(&key, &draft)?;
                }
                host::notify(
                    NotificationLevel::Info,
                    "Apipost",
                    &format!("HTTP {} · {} B", ex.status, ex.body.len()),
                );
                // 官方发送完自动切到 Response，这里保持同样顺序。
                self.request_page = debug_view::RequestPage::Response;
                self.response_tab = debug_view::ResponseTab::Pretty;
                self.debug_history = false;
                self.debug_history_index = None;
                host::refresh_view(debug_view::VIEW);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// 拉取云端接口写成 Markdown 对照表，便于与本地扫描结果比对。
    /// 不直接改源码，避免覆盖用户尚未提交的改动。
    fn pull_cloud(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        if !apipost::has_token() {
            return Err(Error::Failed(
                "还没有配置 Apipost Token，先执行「Apipost: 设置 Token」。".into(),
            ));
        }
        let Some((project_id, _)) = self.ensure_project()? else {
            return Ok(None);
        };
        let remote = apipost::list_remote(&project_id)?;
        let project = ctx.project().ok_or("先打开一个项目")?;
        let mut text = String::from("# Apipost 云端接口\n\n");
        text.push_str(&format!("共 {} 个接口。\n\n", remote.len()));
        for a in &remote {
            text.push_str(&format!("- `{} {}` {}\n", a.method, a.url, a.name));
            if !a.description.is_empty() {
                text.push_str(&format!("  {}\n", a.description.replace('\n', " ")));
            }
        }
        let rel = ".apipost/remote.md";
        project.write_file(rel, &text)?;
        let abs = format!("{}/{}", project.root()?.trim_end_matches('/'), rel);
        host::open_editor(&abs, None)?;
        Ok(Some(format!("已拉取 {} 个云端接口到 {rel}", remote.len())))
    }
}

fn request_page_name(page: debug_view::RequestPage) -> &'static str {
    match page {
        debug_view::RequestPage::Headers => "Header",
        debug_view::RequestPage::Query => "Query",
        debug_view::RequestPage::Path => "Path",
        debug_view::RequestPage::Body => "Body",
        debug_view::RequestPage::Cookies => "Cookie",
        debug_view::RequestPage::Response => "Response",
    }
}

/// 树和调试台共用环境选择器；列表来自调试设置里的 `debugEnvs`。
fn pick_debug_env() -> Result<(), Error> {
    let mut items = vec![PickItem {
        key: debug::DEFAULT_ENV.to_string(),
        label: debug::DEFAULT_ENV.to_string(),
        description: Some("使用 Host 输入框里的地址".into()),
    }];
    for (name, url) in debug::debug_envs() {
        items.push(PickItem {
            key: name.clone(),
            label: name,
            description: Some(url),
        });
    }
    items.push(PickItem {
        key: "__edit__".into(),
        label: "编辑环境设置…".into(),
        description: Some("在设置页维护环境名称和前置地址".into()),
    });
    let Some(selected) = host::pick("选择调试环境", &items)? else {
        return Ok(());
    };
    if selected == "__edit__" {
        host::open_settings(Some("debugging"))?;
    } else {
        debug::set_selected_env(&selected)?;
    }
    Ok(())
}

/// 拉团队/项目列表并让用户选一个，结果写进插件存储。
fn pick_project() -> Result<String, Error> {
    if !apipost::has_token() {
        return Err(Error::Failed(
            "还没有配置 Apipost Token，先执行「Apipost: 设置 Token」。".into(),
        ));
    }
    let list = apipost::projects()?;
    if list.is_empty() {
        return Err(Error::Failed(
            "这个账号下没有项目，先在 Apipost 网页端建一个。".into(),
        ));
    }
    let items: Vec<PickItem> = list
        .iter()
        .map(|p| PickItem {
            key: p.id.clone(),
            label: p.label(),
            description: Some(p.team_id.clone()),
        })
        .collect();
    let Some(id) = host::pick("选择 Apipost 项目", &items)? else {
        return Ok(String::new());
    };
    let label = list
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.label())
        .unwrap_or_default();
    host::storage::set(KEY_PROJECT, &id)?;
    host::storage::set(KEY_PROJECT_LABEL, &label)?;
    Ok(id)
}

impl Plugin for Main {
    fn activate(&mut self, _ctx: &openidea_plugin::Context) -> Result<(), Error> {
        // 改了 Controller 就让缓存失效，否则接口树和 Search Everywhere 里的路由会一直是旧的
        host::subscribe(EventKind::FilesChanged)?;
        host::subscribe(EventKind::SettingsChanged)?;
        self.debug.load_history();
        self.load_manual();
        Ok(())
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        // 接口继承和常量可能跨文件；局部替换会留下过期路由，改由下次访问全量重扫。
        let changed = events.iter().any(|event| match event {
            Event::FilesChanged(files) => files
                .created
                .iter()
                .chain(&files.modified)
                .chain(&files.removed)
                .any(|path| path.ends_with(".java") || path.ends_with(".kt")),
            Event::Other { kind, .. } if kind == "settings-changed" => true,
            _ => false,
        });
        if changed {
            if let Some(root) = ctx.project().and_then(|project| project.root().ok()) {
                let _ = host::storage::delete(&endpoints_cache_key(&root));
                if self
                    .search_index
                    .as_ref()
                    .is_some_and(|index| index.root == normalize_project_root(&root))
                {
                    self.search_index = None;
                }
            }
            if self.cache.is_none() {
                return;
            }
            self.cache = None;
            // Web 页不需要宿主重新渲染；直接把最新树和选中项推回去。
            let _ = self.post_web_state(view::VIEW, ctx);
            let _ = self.post_web_state(manual_view::VIEW, ctx);
        }
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            endpoint_search::ACTION_COMMAND => self.search_api_actions(ctx, arg),
            "refresh" => {
                self.scan(ctx)?;
                host::reveal_view(view::VIEW)?;
                self.post_web_state(view::VIEW, ctx)?;
                let n = self.cache.as_ref().map(|c| c.apis.len()).unwrap_or(0);
                Ok(Some(format!("扫描完成，共 {n} 个接口")))
            }
            "export-openapi" => self.export_docs(ctx, arg, true),
            "export-markdown" => self.export_docs(ctx, arg, false),
            "preview-model" => {
                self.ensure(ctx)?;
                if let Some(key) = arg
                    .map(str::to_string)
                    .or_else(|| self.api_at_editor(ctx).map(|api| view::endpoint_key(&api)))
                    .or_else(|| self.auto_selection.clone())
                    .or_else(|| self.debug_key.clone())
                {
                    self.auto_selection = Some(key);
                }
                self.next_web_tab = Some("model".into());
                host::reveal_view(view::VIEW)?;
                self.post_web_state(view::VIEW, ctx)?;
                Ok(None)
            }
            "upload" => self.upload(ctx, arg, false),
            "upload-update" => self.upload(ctx, arg, true),
            "upload-file" => {
                let editor = ctx.editor().ok_or("先把光标放到 Controller 文件里")?;
                let path = editor.path();
                self.ensure(ctx)?;
                if !self
                    .cache
                    .as_ref()
                    .is_some_and(|c| c.apis.iter().any(|a| a.file == path))
                {
                    return Err(Error::Invalid("当前文件里没有 Spring 接口".into()));
                }
                // 当前文件与树节点上传共用预览和确认，避免菜单入口绕开用户确认。
                self.upload(ctx, Some(&format!("f:{path}")), false)
            }
            "open-http" => self.open_http(ctx, arg),
            "open-source" => self.open_source(ctx, arg),
            "select-project" => {
                let id = pick_project()?;
                if !id.is_empty() {
                    host::notify(
                        NotificationLevel::Info,
                        "Apipost",
                        &format!("已选择项目 {id}"),
                    );
                }
                Ok(None)
            }
            "set-token" => {
                let Some(token) = host::input(
                    "粘贴 Apipost Token（在 Apipost › 个人设置 › 开放接口 里生成）",
                    None,
                )?
                else {
                    return Ok(None);
                };
                let token = token.trim();
                if token.is_empty() {
                    return Err(Error::Invalid("Token 不能为空".into()));
                }
                host::secret_set("apipost-token", token)?;
                host::notify(
                    NotificationLevel::Info,
                    "Apipost",
                    "Token 已保存到系统钥匙串。",
                );
                Ok(None)
            }
            // 官方插件支持账号密码登录，这里补上同样的入口。
            "login-email" => {
                let Some(email) = host::input("Apipost 账号（邮箱）", None)? else {
                    return Ok(None);
                };
                let email = email.trim().to_string();
                if email.is_empty() {
                    return Err(Error::Invalid("账号不能为空".into()));
                }
                let Some(password) = host::input("Apipost 密码", None)? else {
                    return Ok(None);
                };
                if password.is_empty() {
                    return Err(Error::Invalid("密码不能为空".into()));
                }
                let token = apipost::email_login(&email, &password)?;
                host::secret_set("apipost-token", &token)?;
                host::notify(
                    NotificationLevel::Info,
                    "Apipost",
                    "登录成功，Token 已保存到系统钥匙串。",
                );
                Ok(None)
            }
            // 上传环境：优先用设置里配好的环境名和服务器，缺一项才问一次。
            // 这样常规使用不需要任何弹窗，参数也统一在设置页维护。
            "upload-env" => {
                let Some((project_id, _)) = self.ensure_project()? else {
                    return Ok(None);
                };
                let mut name = host::setting_string("uploadEnvName")
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if name.is_empty() {
                    let Some(input) = host::input("环境名称，例如 本地开发", Some("本地开发"))?
                    else {
                        return Ok(None);
                    };
                    name = input.trim().to_string();
                }
                if name.is_empty() {
                    return Err(Error::Invalid("环境名称不能为空".into()));
                }
                let raw = host::setting_string("uploadEnvServers").unwrap_or_default();
                let mut servers: Vec<(String, String)> = Vec::new();
                for line in raw.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some((n, u)) = line.split_once('=') {
                        let (n, u) = (n.trim().to_string(), u.trim().to_string());
                        if !n.is_empty() && !u.is_empty() {
                            servers.push((n, u));
                        }
                    }
                }
                if servers.is_empty() {
                    let Some(url) = host::input(
                        "服务器地址，例如 http://localhost:8080",
                        Some(&http_file::default_host()),
                    )?
                    else {
                        return Ok(None);
                    };
                    servers.push(("默认服务器".to_string(), url.trim().to_string()));
                }
                if servers
                    .iter()
                    .any(|(_, url)| !url.starts_with("http://") && !url.starts_with("https://"))
                {
                    return Err(Error::Invalid(
                        "环境服务器地址必须以 http:// 或 https:// 开头".into(),
                    ));
                }
                let preview = format!(
                    "项目：{project_id}\n环境：{name}\n{}",
                    servers
                        .iter()
                        .map(|(label, url)| format!("{label}: {url}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                if !host::confirm("上传环境到 Apipost", &preview)? {
                    return Ok(None);
                }
                let msg = apipost::create_env(&project_id, &[apipost::Env { name, servers }])?;
                host::notify(NotificationLevel::Info, "Apipost", &msg);
                Ok(None)
            }
            // 分享链接：拿到云端地址后在浏览器里打开。
            "share" => {
                let Some((project_id, _)) = self.ensure_project()? else {
                    return Ok(None);
                };
                let url = apipost::share_link(&project_id)?;
                host::copy_to_clipboard(&url)?;
                host::open_url(&url)?;
                Ok(Some(format!("分享链接已复制并打开：{url}")))
            }
            "test-connection" => {
                let list = apipost::projects()?;
                let label = host::storage::get(KEY_PROJECT_LABEL)?.unwrap_or_default();
                let body = if label.is_empty() {
                    format!("连接成功，账号下有 {} 个项目。", list.len())
                } else {
                    format!(
                        "连接成功，当前项目：{label}；账号下共 {} 个项目。",
                        list.len()
                    )
                };
                host::notify(NotificationLevel::Info, "Apipost", &body);
                Ok(None)
            }
            "open-settings" => {
                host::open_settings(None)?;
                Ok(None)
            }
            "open-records" => {
                let project = ctx.project().ok_or("先打开一个项目")?;
                let rel = ".apipost/records.json";
                if project.read_file(rel).is_err() {
                    return Err(Error::Failed(
                        "还没有保存记录，先在调试区点「保存记录」。".into(),
                    ));
                }
                let abs = format!("{}/{}", project.root()?.trim_end_matches('/'), rel);
                host::open_editor(&abs, None)?;
                Ok(None)
            }
            "help-doc" => {
                host::open_url("https://docs.apipost.cn/")?;
                Ok(None)
            }
            "contact-us" => {
                host::open_url("https://www.apipost.cn/contact")?;
                Ok(None)
            }
            "open-debug" => {
                self.ensure(ctx)?;
                host::reveal_view(view::VIEW)?;
                self.post_web_state(view::VIEW, ctx)?;
                Ok(None)
            }
            "debug-current" => {
                let editor = ctx.editor().ok_or("先把光标放到 Controller 文件里")?;
                let path = editor.path();
                self.ensure(ctx)?;
                let key = self
                    .cache
                    .as_ref()
                    .and_then(|c| c.apis.iter().find(|a| a.file == path))
                    .map(view::endpoint_key);
                self.auto_selection = key.clone();
                self.debug_key = key;
                host::reveal_view(view::VIEW)?;
                self.post_web_state(view::VIEW, ctx)?;
                Ok(None)
            }
            "debug" => {
                // 从接口树右键进入：key 直接带过来，省掉再选一次
                if let Some(k) = arg {
                    let key = if let Some(id) = manual_view::parse_key(k) {
                        let entry = self
                            .manual
                            .iter()
                            .find(|entry| entry.id == id && entry.is_api())
                            .ok_or("请选择手动接口")?;
                        view::manual_endpoint_key(&entry.to_api())
                    } else {
                        k.to_string()
                    };
                    if key.starts_with("e:") {
                        self.auto_selection = Some(key.clone());
                    } else {
                        self.manual_selection = arg.map(str::to_string);
                    }
                    self.debug_key = Some(key);
                    self.debug_history = false;
                }
                let target = if arg.is_some_and(|value| manual_view::parse_key(value).is_some()) {
                    manual_view::VIEW
                } else {
                    view::VIEW
                };
                host::reveal_view(target)?;
                self.post_web_state(target, ctx)?;
                Ok(None)
            }
            "copy-body" | "class-json" => {
                let editor = ctx.editor().ok_or("请先打开 Java 或 Kotlin 源码")?;
                let path = editor.path();
                if !path.ends_with(".java") && !path.ends_with(".kt") {
                    return Err("请先打开 Java 或 Kotlin 源码".into());
                }
                let project = ctx.project().ok_or("先打开一个项目")?;
                let document = editor.document()?;
                let cursor = editor
                    .selections()?
                    .first()
                    .map(|range| range.start)
                    .unwrap_or_default();
                let value =
                    scan::editor_json(&project, &path, &document.text, cursor, id == "copy-body")?;
                host::copy_to_clipboard(&value.to_string())?;
                let label = if id == "copy-body" {
                    "请求体"
                } else {
                    "类 JSON"
                };
                host::notify(
                    NotificationLevel::Info,
                    "Apipost",
                    &format!("{label}已复制到剪贴板。"),
                );
                Ok(None)
            }
            // 当前方法按声明顺序复制首条或全部 URL。
            "copy-url" | "copy-path" | "copy-all-paths" | "copy-query" => {
                self.ensure(ctx)?;
                let routes = self.editor_routes(ctx)?;
                let api = &routes[0];
                let text = match id {
                    "copy-url" => self.full_url(api),
                    "copy-path" => api.path.clone(),
                    "copy-all-paths" => routes
                        .iter()
                        .map(|route| route.path.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => api
                        .params
                        .iter()
                        .filter(|p| p.kind == scan::ParamKind::Query)
                        .map(|p| format!("{}={}", p.name, p.description))
                        .collect::<Vec<_>>()
                        .join("&"),
                };
                host::copy_to_clipboard(&text)?;
                let label = match id {
                    "copy-url" => "完整URL",
                    "copy-path" => "URL",
                    "copy-all-paths" => "全部URL",
                    _ => "查询参数",
                };
                host::notify(
                    NotificationLevel::Info,
                    "Apipost",
                    &format!("{label}已复制到剪贴板。"),
                );
                Ok(None)
            }
            "pull" => self.pull_cloud(ctx),
            "add-manual" => {
                let parent = manual_view::parent_of_arg(arg, &self.manual);
                self.add_manual_flow(&parent)?;
                host::reveal_view(manual_view::VIEW)?;
                self.post_web_state(manual_view::VIEW, ctx)?;
                Ok(None)
            }
            "add-manual-folder" => {
                let parent = manual_view::parent_of_arg(arg, &self.manual);
                self.add_manual_folder_flow(&parent)?;
                host::reveal_view(manual_view::VIEW)?;
                self.post_web_state(manual_view::VIEW, ctx)?;
                Ok(None)
            }
            "rename-manual" => {
                self.rename_manual_flow(arg.ok_or("请选择手动接口或目录")?)?;
                self.post_web_state(manual_view::VIEW, ctx)?;
                Ok(None)
            }
            "remove-manual" => {
                self.remove_manual_flow(arg.ok_or("请选择手动接口或目录")?)?;
                self.post_web_state(manual_view::VIEW, ctx)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }
}

impl Views for Main {
    fn render(
        &mut self,
        view_id: &str,
        _viewport: Option<Viewport>,
        ctx: &Invocation,
    ) -> Result<View, Error> {
        if view_id == debug_view::VIEW {
            return self.render_debug(ctx);
        }
        if view_id == RECORDS_VIEW {
            self.ensure(ctx)?;
            let records = self.debug.all_records();
            if let Some(index) = self.debug_record {
                if let Some(record) = records.get(index) {
                    let text = format!(
                        "{}\n\n请求：\n{}\n\n响应：\n{}",
                        record.summary(),
                        record.request,
                        record.response
                    );
                    return Ok(View::new(openidea_plugin::views::Body::Form(vec![
                        openidea_plugin::views::Field::new(
                            "record",
                            "记录",
                            openidea_plugin::views::FieldValue::readonly_text(&text, true),
                        ),
                    ]))
                    .button(Button::new("back", "返回列表").icon("back"))
                    .button(Button::new("copy", "复制响应").icon("copy")));
                }
            }
            return Ok(debug_view::record_list(&records));
        }
        if view_id == manual_view::VIEW {
            if let Err(error) = self.ensure(ctx) {
                return Ok(View::message(&format!("{error}"))
                    .button(Button::new("settings", "设置").icon("settings")));
            }
            let label = host::storage::get(KEY_PROJECT_LABEL)?.unwrap_or_default();
            let hint = if label.is_empty() {
                "本地项目 · 手动 API，可上传到云端".to_string()
            } else {
                format!("当前团队/项目：{label} · 手动 API")
            };
            return Ok(manual_view::render(
                &self.manual,
                &self.manual_collapsed,
                &hint,
            ));
        }
        if view_id != view::VIEW {
            return Err(Error::NotFound(view_id.into()));
        }
        if let Err(e) = self.ensure(ctx) {
            return Ok(View::message(&format!("{e}"))
                .button(Button::new("refresh", "重试").icon("refresh"))
                .button(Button::new("settings", "设置").icon("settings")));
        }
        let apis = self
            .cache
            .as_ref()
            .map(|cached| cached.apis.clone())
            .unwrap_or_default();
        let hint = self.cache.as_ref().map(|c| c.hint.as_str()).unwrap_or("");
        let root = self
            .cache
            .as_ref()
            .map(|c| c.root.clone())
            .unwrap_or_default();
        Ok(view::render(
            &apis,
            &self.collapsed,
            hint,
            &root,
            &self.tree_query,
        ))
    }

    fn handle(&mut self, view_id: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        // endpoints / manual 已改为 Web 视图，统一走 JSON 消息；
        // 保留下方原生逻辑只会让旧状态和页面状态分叉。
        if view_id == web_view::AUTO_VIEW || view_id == web_view::MANUAL_VIEW {
            let ViewEvent::Message(text) = event else {
                return Ok(());
            };
            if let Err(error) = self.handle_web_message(view_id, &text, ctx) {
                let mut message = error.to_string();
                if message.contains("permission denied") {
                    message.push_str(
                        "。请在 Settings › Plugins › Apipost Helper › 权限 中允许对应主机后重试。",
                    );
                }
                let _ = self.post_web_payload(
                    view_id,
                    serde_json::json!({
                        "type": "error",
                        "message": message,
                    }),
                );
            }
            return Ok(());
        }
        if view_id == debug_view::VIEW {
            return self.handle_debug(event, ctx);
        }
        if view_id == RECORDS_VIEW {
            return self.handle_records(event, ctx);
        }
        if view_id == manual_view::VIEW {
            return self.handle_manual(event, ctx);
        }
        if view_id != view::VIEW {
            return Err(Error::NotFound(view_id.into()));
        }
        match event {
            ViewEvent::Button(id) => match id.as_str() {
                "refresh" => {
                    self.scan(ctx)?;
                    host::refresh_view(view::VIEW);
                }
                "upload" => {
                    self.upload(ctx, None, false)?;
                }
                "http" => {
                    self.open_http(ctx, None)?;
                }
                "share" => {
                    let Some((project_id, _)) = self.ensure_project()? else {
                        return Ok(());
                    };
                    let url = apipost::share_link(&project_id)?;
                    host::copy_to_clipboard(&url)?;
                    host::open_url(&url)?;
                    host::notify(
                        NotificationLevel::Info,
                        "Apipost",
                        &format!("分享链接已复制并打开：{url}"),
                    );
                }
                "settings" => host::open_settings(None)?,
                "upload-settings" => host::open_settings(Some("upload"))?,
                "global-params" => host::open_settings(Some("debugging"))?,
                "expand-all" => {
                    self.collapsed.clear();
                    host::refresh_view(view::VIEW);
                }
                "collapse-all" => {
                    let root = self
                        .cache
                        .as_ref()
                        .map(|c| c.root.clone())
                        .unwrap_or_default();
                    let apis = self.all_apis();
                    self.collapsed = view::container_keys(&apis, &root);
                    host::refresh_view(view::VIEW);
                }
                "env" => {
                    pick_debug_env()?;
                    host::refresh_view(view::VIEW);
                }
                "search" => {
                    if let Some(q) =
                        host::input("搜索接口（名称、路径或注释）", Some(&self.tree_query))?
                    {
                        self.tree_query = q;
                        host::refresh_view(view::VIEW);
                    }
                }
                _ => {}
            },
            ViewEvent::Activate(key) => {
                // 双击接口跳源码；双击目录只做展开
                if key.starts_with("e:") {
                    self.open_source(ctx, Some(&key))?;
                }
            }
            ViewEvent::Expand(_) | ViewEvent::Collapse(_) => {
                view::track(&event, &mut self.collapsed);
                host::refresh_view(view::VIEW);
            }
            _ => {}
        }
        Ok(())
    }
}

impl SearchProvider for Main {
    fn search(
        &mut self,
        category: &str,
        query: &str,
        limit: u32,
        ctx: &Invocation,
    ) -> Result<SearchPage, Error> {
        if category != endpoint_search::CATEGORY || limit == 0 {
            return Ok(SearchPage::default());
        }
        let Some(project) = ctx.project() else {
            return Ok(SearchPage::default());
        };
        let root = project.root()?;
        let root = normalize_project_root(&root);
        if self
            .search_index
            .as_ref()
            .is_none_or(|index| index.root != root)
        {
            self.search_index = self
                .cache
                .as_ref()
                .filter(|cached| normalize_project_root(&cached.root) == root)
                .map(|cached| endpoint_search::SearchIndex::from_apis(root, &cached.apis))
                .or_else(|| {
                    let raw = host::storage::get(&endpoints_cache_key(root)).ok()??;
                    endpoint_search::SearchIndex::from_json(root, &raw)
                });
        }
        // Search Everywhere 查询有严格的后台时限，未建立索引时由用户显式刷新。
        Ok(self
            .search_index
            .as_ref()
            .map(|index| index.search(&project, query, limit))
            .unwrap_or_else(|| endpoint_search::refresh_hint(limit)))
    }
}

impl EndpointsProvider for Main {
    fn endpoints(&mut self, ctx: &Invocation) -> Result<Vec<Endpoint>, Error> {
        self.ensure(ctx)?;
        let apis = self
            .cache
            .as_ref()
            .map(|c| c.apis.as_slice())
            .unwrap_or(&[]);
        Ok(apis
            .iter()
            .map(|a| Endpoint {
                method: Some(a.method.clone()),
                path: a.path.clone(),
                framework: "Spring".into(),
                handler: Some(format!("{}.{}", a.class_name, a.name)),
                location: Location {
                    path: a.file.clone(),
                    range: Range::new(
                        Position::new(a.line, a.column),
                        Position::new(a.line, a.column),
                    ),
                },
            })
            .collect())
    }
}

impl Details for Main {
    /// 下方明细面板：官方是「上接口树、下请求/响应」，宿主用视图的 detail 面板实现。
    /// 接口树选中接口后，这里给出请求预览、响应和原始报文。
    fn detail(&mut self, view: &str, key: &str, ctx: &Invocation) -> Result<Vec<Tab>, Error> {
        if view == view::VIEW {
            self.ensure(ctx)?;
            let Some(api) = self.find_api(key) else {
                return Ok(vec![Tab::new(
                    "request",
                    "请求",
                    Pane::Message("选中一个接口查看请求。".into()),
                )]);
            };
            let classes = self
                .cache
                .as_ref()
                .map(|c| c.classes.clone())
                .unwrap_or_default();
            let draft = self.draft_for(key, &api, &classes);
            let mut tabs = vec![Tab::new(
                "request",
                "请求",
                Pane::Text(crate::debug::request_text_preview(&api, &draft)),
            )];
            match &self.debug.last {
                Some((last_key, ex)) if last_key == key => {
                    tabs.push(Tab::new(
                        "response",
                        "响应",
                        Pane::Text(debug_view::response_text(ex)),
                    ));
                    tabs.push(Tab::new("raw", "原始", Pane::Text(ex.body.clone())));
                }
                _ => tabs.push(Tab::new(
                    "response",
                    "响应",
                    Pane::Message(
                        "还没有发送过请求。双击接口打开调试台，或在调试台点「发送」。".into(),
                    ),
                )),
            }
            return Ok(tabs);
        }
        if view == manual_view::VIEW {
            self.ensure(ctx)?;
            let Some(id) = manual_view::parse_key(key) else {
                return Ok(vec![Tab::new(
                    "request",
                    "请求",
                    Pane::Message("选中一个手动接口查看请求。".into()),
                )]);
            };
            let Some(entry) = self
                .manual
                .iter()
                .find(|entry| entry.id == id && entry.is_api())
            else {
                return Ok(vec![Tab::new(
                    "request",
                    "请求",
                    Pane::Message("选中一个手动接口查看请求。".into()),
                )]);
            };
            let api = entry.to_api();
            let api_key = view::manual_endpoint_key(&api);
            let classes = self
                .cache
                .as_ref()
                .map(|cached| cached.classes.clone())
                .unwrap_or_default();
            let draft = self.draft_for(&api_key, &api, &classes);
            let mut tabs = vec![Tab::new(
                "request",
                "请求",
                Pane::Text(debug::request_text_preview(&api, &draft)),
            )];
            if let Some((last_key, ex)) = &self.debug.last {
                if last_key == &api_key {
                    tabs.push(Tab::new(
                        "response",
                        "响应",
                        Pane::Text(debug_view::response_text(ex)),
                    ));
                    tabs.push(Tab::new("raw", "原始", Pane::Text(ex.body.clone())));
                }
            }
            return Ok(tabs);
        }
        if view != debug_view::VIEW {
            return Ok(Vec::new());
        }
        let tabs = match &self.debug.last {
            Some((last_key, ex)) if last_key == key => vec![
                Tab::new(
                    "response",
                    "响应",
                    Pane::Text(debug_view::response_text(ex)),
                ),
                Tab::new("raw", "原始", Pane::Text(ex.body.clone())),
            ],
            _ => vec![Tab::new(
                "response",
                "响应",
                Pane::Message("还没有发送过请求。".into()),
            )],
        };
        Ok(tabs)
    }
}

impl Providers for Main {
    /// `.http` 文件里输入接口路径时，用上次扫描缓存补全已识别的接口。
    fn completion(
        &mut self,
        doc: &Document,
        at: openidea_plugin::Position,
        _trigger: Option<&str>,
    ) -> Vec<CompletionItem> {
        if !doc.path.ends_with(".http") {
            return Vec::new();
        }
        let Some(offset) = openidea_plugin::text::offset(&doc.text, at) else {
            return Vec::new();
        };
        let line_start = doc.text[..offset].rfind('\n').map_or(0, |i| i + 1);
        let before = doc.text[line_start..offset].trim_end();
        if before.is_empty() {
            return Vec::new();
        }
        let token = before.rsplit(char::is_whitespace).next().unwrap_or("");
        let path_pos = if let Some(idx) = token.find("://") {
            token[idx + 3..].find('/').map(|i| idx + 3 + i)
        } else if token.starts_with('/') {
            Some(0)
        } else {
            None
        };
        let Some(path_pos) = path_pos else {
            return Vec::new();
        };
        let token_start = offset - token.len();
        let path_start = token_start + path_pos;
        let typed = &token[path_pos..];
        let typed_lower = typed.to_ascii_lowercase();
        let Some(root) = host::project_of(&doc.path)
            .and_then(|project| project.root().ok())
            .map(|root| normalize_project_root(&root).to_string())
        else {
            return Vec::new();
        };
        let Ok(Some(raw)) = host::storage::get(&endpoints_cache_key(&root)) else {
            return Vec::new();
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Vec::new();
        };
        let cached_root = value
            .get("root")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if normalize_project_root(cached_root) != root {
            return Vec::new();
        }
        let Some(list) = value.get("endpoints").and_then(serde_json::Value::as_array) else {
            return Vec::new();
        };
        let range = Range::new(
            openidea_plugin::text::position(&doc.text, path_start),
            openidea_plugin::text::position(&doc.text, offset),
        );
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for entry in list.iter() {
            let Some(path) = entry.get("path").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let lower = path.to_ascii_lowercase();
            if !lower.contains(&typed_lower) || !seen.insert(path.to_string()) {
                continue;
            }
            let method = entry
                .get("method")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("GET");
            let summary = entry
                .get("summary")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            // 路径不是函数调用，用 Reference 避免宿主自动补上 `()`
            let mut item = CompletionItem::new(path, CompletionKind::Reference);
            item.insert_text = path.to_string();
            item.replace = Some(range);
            item.filter_text = Some(path.to_string());
            item.detail = Some(format!("{method} {summary}"));
            item.sort_text = Some(format!(
                "{}{}",
                if lower.starts_with(&typed_lower) {
                    "0"
                } else {
                    "1"
                },
                path
            ));
            out.push(item);
        }
        out.sort_by(|a, b| a.sort_text.cmp(&b.sort_text));
        out.truncate(200);
        out
    }

    /// 编辑器行标记：只解析当前文档，满足 50ms 的调用预算，
    /// 不依赖全项目扫描是否已经完成。
    fn line_markers(&mut self, doc: &Document) -> Vec<LineMarker> {
        if !doc.path.ends_with(".java") && !doc.path.ends_with(".kt") {
            return Vec::new();
        }
        let (apis, _) = scan::scan_text(&doc.path, &doc.text);
        apis.into_iter()
            .filter(|a| !a.ignored && a.route_order == 0)
            .map(|a| LineMarker {
                line: a.line,
                icon: Some("run".into()),
                tooltip: format!("{} {}\n点击在调试台打开", a.method, a.path),
                target: Some(Location {
                    path: doc.path.clone(),
                    range: Range::new(
                        Position::new(a.line, a.column),
                        Position::new(a.line, a.column),
                    ),
                }),
            })
            .collect()
    }
}

register_plugin!(Main, views, endpoints, details, providers, search);

#[cfg(test)]
mod editor_json_tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn apipost_search_uses_cached_routes_and_opens_native_actions() {
        use openidea_plugin::search::SearchTarget;

        let mock = MockHost::install();
        mock.set_project_root(Some("/project"));
        let source = r#"@RestController
@RequestMapping({"web/device/gimbal/operate", "mapi/device/gimbal/operate"})
public class GimbalController {
    /** 转动云台到指定姿态, msgId = 100 */
    @PostMapping("/rotateGimbalAction")
    public void rotate(@RequestBody String req) {}
    @GetMapping(value = "/stop", name = "停止")
    public void stop() {}
}"#;
        mock.add_file("GimbalController.java", source);
        let mut plugin = Main::default();
        let ctx = mock.invocation();
        let category = endpoint_search::CATEGORY;
        let initial = plugin.search(category, "", 50, &ctx).unwrap();
        assert!(matches!(
            &initial.items[0].target,
            SearchTarget::Command { id, .. } if id == "refresh"
        ));
        assert!(plugin.cache.is_none());

        plugin.scan(&ctx).unwrap();
        let all = plugin.search(category, "", 50, &ctx).unwrap();
        assert_eq!(all.items.len(), 4);
        assert!(!all.has_more);
        let limited = plugin.search(category, "", 1, &ctx).unwrap();
        assert_eq!(limited.items.len(), 1);
        assert!(limited.has_more);
        assert!(
            plugin
                .search(category, "", 0, &ctx)
                .unwrap()
                .items
                .is_empty()
        );
        let page = plugin
            .search(category, "云台姿态ROTATEGIMBALAction", 50, &ctx)
            .unwrap();
        assert_eq!(page.items.len(), 2);
        for item in &page.items {
            assert!(item.title.contains("转动云台到指定姿态"));
            let SearchTarget::Location(location) = &item.target else {
                panic!("应为源码位置")
            };
            assert_eq!(location.path, "/project/GimbalController.java");
            assert_eq!(location.range.start, Position::new(4, 4));
        }
        assert!(
            plugin
                .search(category, "姿态云台", 50, &ctx)
                .unwrap()
                .items
                .is_empty()
        );
        assert!(
            plugin
                .search("other", "", 50, &ctx)
                .unwrap()
                .items
                .is_empty()
        );

        // 新实例仅使用持久化索引，搜索时没有执行整项目扫描。
        let mut fresh = Main::default();
        let page = fresh
            .search(category, "云台姿态mapiROTATEGIMBALAction", 50, &ctx)
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(
            page.items[0]
                .title
                .contains("/mapi/device/gimbal/operate/rotateGimbalAction")
        );
        assert!(fresh.cache.is_none());
        assert_eq!(fresh.search_index.as_ref().unwrap().root, "/project");

        let page = fresh
            .search(category, "操作:云台姿态mapiROTATEGIMBALAction", 50, &ctx)
            .unwrap();
        let SearchTarget::Command { id, arg } = &page.items[0].target else {
            panic!("应为接口操作命令")
        };
        assert_eq!(id, endpoint_search::ACTION_COMMAND);
        for action in [
            "copy-all-paths",
            "copy-path",
            "open-source",
            "preview-model",
        ] {
            mock.answer_next_prompt(Some(&[action]));
            fresh.run_command(id, &ctx, arg.as_deref()).unwrap();
            match action {
                "copy-all-paths" => assert_eq!(
                    mock.clipboard().unwrap(),
                    "/web/device/gimbal/operate/rotateGimbalAction\n/mapi/device/gimbal/operate/rotateGimbalAction"
                ),
                "copy-path" => assert_eq!(
                    mock.clipboard().unwrap(),
                    "/web/device/gimbal/operate/rotateGimbalAction"
                ),
                "open-source" => assert!(
                    mock.opened_locations()
                        .iter()
                        .any(|(path, line, _)| path == "/project/GimbalController.java"
                            && *line == 4)
                ),
                "preview-model" => assert!(mock.view_messages().iter().any(|(_, payload)| {
                    serde_json::from_str::<serde_json::Value>(payload)
                        .ok()
                        .is_some_and(|value| value["activeTab"] == "model")
                })),
                _ => unreachable!(),
            }
        }
        // 没有打开接口树的搜索实例也要在源码变化后丢弃旧索引。
        let mut search_only = Main::default();
        assert_eq!(
            search_only
                .search(category, "", 50, &ctx)
                .unwrap()
                .items
                .len(),
            4
        );
        search_only.handle_events(
            &[Event::FilesChanged(openidea_plugin::FilesChanged {
                modified: vec!["/project/GimbalController.java".into()],
                ..Default::default()
            })],
            &ctx,
        );
        let invalidated = search_only.search(category, "", 50, &ctx).unwrap();
        assert!(
            matches!(&invalidated.items[0].target, SearchTarget::Command { id, .. } if id == "refresh")
        );
        // 搜索索引按项目隔离，其他项目不会显示上一项目的接口。
        mock.set_project_root(Some("/other"));
        let other = fresh
            .search(category, "云台姿态", 50, &mock.invocation())
            .unwrap();
        assert!(
            matches!(&other.items[0].target, SearchTarget::Command { id, .. } if id == "refresh")
        );
    }

    #[test]
    fn copy_urls_selects_current_method_and_preserves_declaration_order() {
        let mock = MockHost::install();
        mock.set_project_root(Some("/project"));
        mock.set_setting("defaultHost", r#""http://localhost:10092""#);
        let source = r#"@RestController
@RequestMapping({"web", "mapi", "admin"})
public class CameraController {
    @GetMapping("/earlier")
    public void earlier() {}
    @PostMapping({"operate", "reset"})
    public void control(@RequestBody String req) throws Exception {
        System.out.println(req);
    }
    @GetMapping("/later")
    public void later() {}
}"#;
        mock.add_file("CameraController.java", source);
        mock.open_editor(
            "/project/CameraController.java",
            "java",
            source,
            &[(7, 20, 7, 20)],
        );
        let expected =
            "/web/operate\n/web/reset\n/mapi/operate\n/mapi/reset\n/admin/operate\n/admin/reset";
        let mut plugin = Main::default();
        for (command, text) in [
            ("copy-url", "http://localhost:10092/web/operate"),
            ("copy-path", "/web/operate"),
            ("copy-all-paths", expected),
        ] {
            plugin
                .run_command(command, &mock.invocation(), None)
                .unwrap();
            assert_eq!(mock.clipboard().as_deref(), Some(text));
        }
        // 项目缓存按地址排序，与源码声明顺序不同。
        let cached = plugin.cache.as_ref().unwrap();
        let selected = cached
            .apis
            .iter()
            .find(|api| api.path == "/admin/reset")
            .unwrap();
        let key = view::endpoint_key(selected);
        assert_eq!(
            cached
                .apis
                .iter()
                .filter(|api| api.name == "control")
                .count(),
            6
        );
        for (op, text) in [
            ("copyUrl", "http://localhost:10092/web/operate"),
            ("copyPath", "/web/operate"),
            ("copyAllPaths", expected),
        ] {
            plugin
                .handle_web_message(
                    web_view::AUTO_VIEW,
                    &serde_json::json!({"op": op, "key": key}).to_string(),
                    &mock.invocation(),
                )
                .unwrap();
            assert_eq!(mock.clipboard().as_deref(), Some(text));
        }
    }

    #[test]
    fn both_copy_commands_convert_standalone_dto_from_editor() {
        let mock = MockHost::install();
        mock.set_project_root(Some("/project"));
        mock.open_editor(
            "/project/LiveReq.java",
            "java",
            r#"import java.util.List;
@Getter
@Setter
public class LiveReq {
    private List<String> vhostList;
    private List<String> appList;
    private List<String> streamList;
    private List<String> dataList;
    private String vhost;
    private String app;
    private String stream;
    private String clientId;
    private String streamId;
    private Boolean isPush;
}"#,
            &[(3, 13, 3, 13)],
        );
        let expected = serde_json::json!({
            "vhostList": [""], "appList": [""], "streamList": [""], "dataList": [""],
            "vhost": "", "app": "", "stream": "", "clientId": "", "streamId": "", "isPush": false
        });
        let mut plugin = Main::default();
        for command in ["class-json", "copy-body"] {
            plugin
                .run_command(command, &mock.invocation(), None)
                .unwrap();
            let actual: serde_json::Value =
                serde_json::from_str(&mock.clipboard().unwrap()).unwrap();
            assert_eq!(actual, expected);
            assert!(plugin.cache.is_none());
        }
    }

    #[test]
    fn copy_body_uses_current_controller_method_and_class_json_uses_inner_class() {
        let mock = MockHost::install();
        mock.set_project_root(Some("/project"));
        let source = r#"@RestController
public class ApiController {
    @GetMapping("/first")
    public void first() {}
    @PostMapping("/second")
    public void second(@RequestBody AssetReq req) {}
    public static class AssetReq {
        private String name;
    }
}"#;
        let mut plugin = Main::default();
        mock.open_editor(
            "/project/ApiController.java",
            "java",
            source,
            &[(5, 17, 5, 17)],
        );
        plugin
            .run_command("copy-body", &mock.invocation(), None)
            .unwrap();
        assert_eq!(mock.clipboard().unwrap(), r#"{"name":""}"#);
        mock.open_editor(
            "/project/ApiController.java",
            "java",
            source,
            &[(6, 25, 6, 25)],
        );
        plugin
            .run_command("class-json", &mock.invocation(), None)
            .unwrap();
        assert_eq!(mock.clipboard().unwrap(), r#"{"name":""}"#);
    }
}
