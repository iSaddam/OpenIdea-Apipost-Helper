//! Apipost Helper for OpenIDEA: 扫描 Spring Controller，形成接口树，
//! 一键生成内置 HTTP Client 请求，或同步到 Apipost 云端。

mod apipost;
mod http_file;
mod scan;
mod view;


use std::collections::{HashMap, HashSet};

use openidea_plugin::endpoints::{Endpoint, EndpointsProvider};
use openidea_plugin::views::{Button, View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Error, Event, EventKind, Invocation, Location, NotificationLevel, PickItem, Plugin, Position, Range, host,
    register_plugin,
};

use scan::{Api, ClassInfo};

/// Controller 文件上限：真到几千个 Controller 的项目，全量扫也没有意义，
/// 不如把预算留给响应速度。
const MAX_CONTROLLER_FILES: usize = 4_000;
const KEY_PROJECT: &str = "apipost.project";
const KEY_PROJECT_LABEL: &str = "apipost.projectLabel";

#[derive(Default)]
pub struct Main {
    /// 用户收起的树节点，只在当前实例里记，丢了也只是重新展开。
    collapsed: HashSet<String>,
    /// 上次扫描结果，按项目根路径缓存，切窗口时不会串数据。
    cache: Option<Cached>,
}

struct Cached {
    root: String,
    apis: Vec<Api>,
    classes: HashMap<String, ClassInfo>,
    /// 树底部显示扫描范围，便于判断有没有漏扫。
    hint: String,
}

impl Main {
    fn scan(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let project = ctx.project().ok_or("先打开一个项目")?;
        let root = project.root()?;
        let out = scan::scan_project(&project, MAX_CONTROLLER_FILES)?;
        let mut hint = format!("{} 个接口 · 扫描 {} 个 Controller 文件", out.apis.len(), out.files);
        if out.limit_hit {
            hint.push_str(" · 已达到检索上限，可能不完整");
        }
        self.cache = Some(Cached { root, apis: out.apis, classes: out.classes, hint });
        Ok(())
    }

    /// 缓存命中就直接用，避免每次点按钮都全量扫描。
    fn ensure(&mut self, ctx: &Invocation) -> Result<&Cached, Error> {
        let project = ctx.project().ok_or("先打开一个项目")?;
        let root = project.root()?;
        let stale = self.cache.as_ref().is_none_or(|c| c.root != root);
        if stale {
            self.scan(ctx)?;
        }
        Ok(self.cache.as_ref().expect("just scanned"))
    }

    /// 按 key 找接口；没有 key 时返回全部。
    fn pick(&self, key: Option<&str>) -> Vec<Api> {
        let Some(cached) = &self.cache else { return Vec::new() };
        let Some(key) = key else { return cached.apis.clone() };
        if let Some((line, method, path)) = view::parse_endpoint_key(key) {
            return cached
                .apis
                .iter()
                .filter(|a| a.line == line && a.method == method && a.path == path)
                .cloned()
                .collect();
        }
        if let Some(class) = key.strip_prefix("c:") {
            return cached.apis.iter().filter(|a| a.class_name == class).cloned().collect();
        }
        if let Some(pkg) = key.strip_prefix("p:") {
            return cached.apis.iter().filter(|a| a.package == pkg).cloned().collect();
        }
        cached.apis.clone()
    }

    /// 上传前确认项目和目录，缺什么就当场补，不把用户踢回设置页。
    fn ensure_project(&self) -> Result<(String, String), Error> {
        let mut project_id = host::storage::get(KEY_PROJECT)?.unwrap_or_default();
        if project_id.is_empty() {
            let picked = pick_project()?;
            project_id = picked;
        }
        let parent = host::setting_string("parentId").unwrap_or_default();
        let parent = if parent.trim().is_empty() { "0".to_string() } else { parent.trim().to_string() };
        Ok((project_id, parent))
    }

    fn upload(&mut self, ctx: &Invocation, key: Option<&str>) -> Result<Option<String>, Error> {
        self.ensure(ctx)?;
        let apis = self.pick(key);
        if apis.is_empty() {
            return Err(Error::Invalid("选中的节点下没有接口".into()));
        }
        if !apipost::has_token() {
            return Err(Error::Failed("还没有配置 Apipost Token，先执行「Apipost: 设置 Token」。".into()));
        }
        let (project_id, parent) = self.ensure_project()?;
        let classes = self.cache.as_ref().map(|c| &c.classes).cloned().unwrap_or_default();
        let msg = apipost::upload(&apis, &project_id, &parent, &classes)?;
        host::notify(NotificationLevel::Info, "Apipost", &msg);
        Ok(None)
    }

    /// 生成 .http 并打开。写真实文件而不是虚拟标签页，是因为内置 HTTP Client
    /// 只会给磁盘上的 .http 文件挂运行按钮。
    fn open_http(&mut self, ctx: &Invocation, key: Option<&str>) -> Result<Option<String>, Error> {
        self.ensure(ctx)?;
        let apis = self.pick(key);
        if apis.is_empty() {
            return Err(Error::Invalid("选中的节点下没有接口".into()));
        }
        let classes = self.cache.as_ref().map(|c| &c.classes).cloned().unwrap_or_default();
        let text = http_file::render_many(&apis, &classes, &http_file::default_host());

        let project = ctx.project().ok_or("先打开一个项目")?;
        let name = if apis.len() == 1 {
            format!("{}_{}", apis[0].class_name, apis[0].name)
        } else {
            apis.first().map(|a| a.class_name.clone()).unwrap_or_else(|| "api".into())
        };
        let rel = format!(".apipost/{name}.http");
        // 内容没变就不重写：文件开着且有未保存修改时 write_file 会直接拒绝，
        // 而重复点“生成”是最常见的操作。
        let unchanged = project.read_file(&rel).is_ok_and(|old| old == text);
        if !unchanged {
            project.write_file(&rel, &text).map_err(|e| {
                Error::Failed(format!("写入 {rel} 失败（{e}）。如果这个文件正在编辑器里打开，先保存或关掉标签页。"))
            })?;
        }
        let abs = format!("{}/{}", project.root()?.trim_end_matches('/'), rel);
        host::open_editor(&abs, None)?;
        Ok(Some(format!("已生成 {}（{} 个接口）", rel, apis.len())))
    }

    fn open_source(&mut self, ctx: &Invocation, key: Option<&str>) -> Result<Option<String>, Error> {
        self.ensure(ctx)?;
        let apis = self.pick(key);
        let Some(api) = apis.first() else {
            return Err(Error::Invalid("这个节点没有对应的源码位置".into()));
        };
        host::open_location(&api.file, api.line, api.column)?;
        Ok(None)
    }
}

/// 拉团队/项目列表并让用户选一个，结果写进插件存储。
fn pick_project() -> Result<String, Error> {
    if !apipost::has_token() {
        return Err(Error::Failed("还没有配置 Apipost Token，先执行「Apipost: 设置 Token」。".into()));
    }
    let list = apipost::projects()?;
    if list.is_empty() {
        return Err(Error::Failed("这个账号下没有项目，先在 Apipost 网页端建一个。".into()));
    }
    let items: Vec<PickItem> = list
        .iter()
        .map(|p| PickItem { key: p.id.clone(), label: p.label(), description: Some(p.team_id.clone()) })
        .collect();
    let Some(id) = host::pick("选择 Apipost 项目", &items)? else { return Err(Error::Cancelled) };
    let label = list.iter().find(|p| p.id == id).map(|p| p.label()).unwrap_or_default();
    host::storage::set(KEY_PROJECT, &id)?;
    host::storage::set(KEY_PROJECT_LABEL, &label)?;
    Ok(id)
}

impl Plugin for Main {
    fn activate(&mut self, _ctx: &openidea_plugin::Context) -> Result<(), Error> {
        // 改了 Controller 就让缓存失效，否则接口树和 Search Everywhere 里的路由会一直是旧的
        host::subscribe(EventKind::FilesChanged)?;
        Ok(())
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        // 只重扫变动的文件：整个项目一次要一秒多，而保存动作很频繁。
        // 缓存还没建立时不用管，第一次 render 会全量扫描。
        let Some(cache) = self.cache.as_mut() else { return };
        let Some(project) = ctx.project() else { return };
        let mut changed = false;
        for e in events {
            let Event::FilesChanged(files) = e else { continue };
            for path in files.created.iter().chain(&files.modified) {
                if !path.ends_with(".java") {
                    continue;
                }
                let Ok(text) = project.read_file(path) else { continue };
                let (apis, classes) = scan::scan_text(path, &text);
                cache.apis.retain(|a| a.file != *path);
                cache.apis.extend(apis);
                for info in classes {
                    cache.classes.insert(info.name.clone(), info);
                }
                changed = true;
            }
            for path in &files.removed {
                let before = cache.apis.len();
                cache.apis.retain(|a| a.file != *path);
                changed |= cache.apis.len() != before;
            }
        }
        if changed {
            cache.apis.sort_by(|a, b| a.class_name.cmp(&b.class_name).then(a.path.cmp(&b.path)));
            host::refresh_view(view::VIEW);
        }
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "refresh" => {
                self.scan(ctx)?;
                host::refresh_view(view::VIEW);
                host::reveal_view(view::VIEW)?;
                let n = self.cache.as_ref().map(|c| c.apis.len()).unwrap_or(0);
                Ok(Some(format!("扫描完成，共 {n} 个接口")))
            }
            "upload" => self.upload(ctx, arg),
            "upload-file" => {
                let editor = ctx.editor().ok_or("先把光标放到 Controller 文件里")?;
                let path = editor.path();
                self.ensure(ctx)?;
                let picked: Vec<Api> = self
                    .cache
                    .as_ref()
                    .map(|c| c.apis.iter().filter(|a| a.file == path).cloned().collect())
                    .unwrap_or_default();
                if picked.is_empty() {
                    return Err(Error::Invalid("当前文件里没有 Spring 接口".into()));
                }
                if !apipost::has_token() {
                    return Err(Error::Failed("还没有配置 Apipost Token，先执行「Apipost: 设置 Token」。".into()));
                }
                let (project_id, parent) = self.ensure_project()?;
                let classes = self.cache.as_ref().map(|c| &c.classes).cloned().unwrap_or_default();
                let msg = apipost::upload(&picked, &project_id, &parent, &classes)?;
                host::notify(NotificationLevel::Info, "Apipost", &msg);
                Ok(None)
            }
            "open-http" => self.open_http(ctx, arg),
            "open-source" => self.open_source(ctx, arg),
            "select-project" => {
                let id = pick_project()?;
                host::notify(NotificationLevel::Info, "Apipost", &format!("已选择项目 {id}"));
                Ok(None)
            }
            "set-token" => {
                let Some(token) = host::input("粘贴 Apipost Token（在 Apipost › 个人设置 › 开放接口 里生成）", None)? else {
                    return Err(Error::Cancelled);
                };
                let token = token.trim();
                if token.is_empty() {
                    return Err(Error::Invalid("Token 不能为空".into()));
                }
                host::secret_set("apipost-token", token)?;
                host::notify(NotificationLevel::Info, "Apipost", "Token 已保存到系统钥匙串。");
                Ok(None)
            }
            "test-connection" => {
                let list = apipost::projects()?;
                let label = host::storage::get(KEY_PROJECT_LABEL)?.unwrap_or_default();
                let body = if label.is_empty() {
                    format!("连接成功，账号下有 {} 个项目。", list.len())
                } else {
                    format!("连接成功，当前项目：{label}；账号下共 {} 个项目。", list.len())
                };
                host::notify(NotificationLevel::Info, "Apipost", &body);
                Ok(None)
            }
            "open-settings" => {
                host::open_settings(None)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }
}

impl Views for Main {
    fn render(&mut self, view_id: &str, _viewport: Option<Viewport>, ctx: &Invocation) -> Result<View, Error> {
        if view_id != view::VIEW {
            return Err(Error::NotFound(view_id.into()));
        }
        if let Err(e) = self.ensure(ctx) {
            return Ok(View::message(&format!("{e}"))
                .button(Button::new("refresh", "重试").icon("refresh"))
                .button(Button::new("settings", "设置").icon("settings")));
        }
        let (apis, hint) = self
            .cache
            .as_ref()
            .map(|c| (c.apis.as_slice(), c.hint.as_str()))
            .unwrap_or((&[], ""));
        Ok(view::render(apis, &self.collapsed, hint))
    }

    fn handle(&mut self, view_id: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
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
                    self.upload(ctx, None)?;
                }
                "http" => {
                    self.open_http(ctx, None)?;
                }
                "settings" => host::open_settings(None)?,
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

impl EndpointsProvider for Main {
    fn endpoints(&mut self, ctx: &Invocation) -> Result<Vec<Endpoint>, Error> {
        self.ensure(ctx)?;
        let apis = self.cache.as_ref().map(|c| c.apis.as_slice()).unwrap_or(&[]);
        Ok(apis
            .iter()
            .map(|a| Endpoint {
                method: Some(a.method.clone()),
                path: a.path.clone(),
                framework: "Spring".into(),
                handler: Some(format!("{}.{}", a.class_name, a.name)),
                location: Location {
                    path: a.file.clone(),
                    range: Range::new(Position::new(a.line, a.column), Position::new(a.line, a.column)),
                },
            })
            .collect())
    }
}

register_plugin!(Main, views, endpoints);

