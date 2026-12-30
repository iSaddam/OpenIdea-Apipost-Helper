//! 依赖 Jar 内的 DTO 解析：项目源码里常引用框架或公共包里的请求体/基类，
//! 只扫项目 .java 会把这类字段整段漏掉。这里借助宿主依赖清单定位本地 Jar，
//! 直接读取 class 文件里的字段、泛型签名和校验注解，不启动额外进程。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read;

use openidea_plugin::{Error, Project, host};

use crate::scan::{Api, ClassInfo, Field, ParamKind};

/// 单个依赖 Jar 过大时放弃，避免读取预算被少数包含大量资源的包耗尽。
/// 宿主单文件读取上限为 16 MiB，保持一致避免误判。
const MAX_JAR_BYTES: usize = 16 * 1024 * 1024;
/// 依赖 Jar 最多处理数量，保留预算给项目源码扫描和界面刷新。
const MAX_JARS: usize = 160;
/// 缓存过多时整体清空，避免长期占用过多内存。
const MAX_CACHED_JARS: usize = 256;

#[derive(Clone, Debug, Default)]
struct JarCache {
    /// 简单类名 → Jar 内的 class 条目，避免下次重复解压索引。
    entries: HashMap<String, Vec<ZipEntry>>,
    /// 已解析过的 DTO 字段信息。
    parsed: HashMap<String, Vec<ClassInfo>>,
}

thread_local! {
    static JAR_CACHE: RefCell<HashMap<String, JarCache>> = RefCell::new(HashMap::new());
}

/// 解析依赖 Jar 中缺失的 DTO。返回补入的类数量。
pub fn resolve_classes(
    project: &Project,
    apis: &[Api],
    classes: &mut HashMap<String, ClassInfo>,
) -> usize {
    if matches!(
        host::setting_string("dependencyJars")
            .as_deref()
            .map(str::trim),
        Some("0") | Some("false") | Some("关闭")
    ) {
        return 0;
    }
    let mut wanted = collect_wanted(apis, classes);
    if wanted.is_empty() {
        return 0;
    }
    // 优先用宿主的依赖解析结果；Maven 尚未同步或缺少 build.read 时，
    // 直接从 pom / Gradle 构建文件收集坐标，保证本地仓库里的 DTO 仍能解析。
    let mut coordinates: Vec<(String, String, String)> = project
        .build_dependencies(None)
        .unwrap_or_default()
        .into_iter()
        .filter(|dep| {
            !dep.group.trim().is_empty()
                && !dep.artifact.trim().is_empty()
                && !dep.version.trim().is_empty()
        })
        .map(|dep| (dep.group, dep.artifact, dep.version))
        .collect();
    coordinates.extend(read_build_coordinates(project));
    let mut jars: Vec<String> = Vec::new();
    let mut seen_coords = HashSet::new();
    for (group, artifact, version) in coordinates {
        if group.trim().is_empty() || artifact.trim().is_empty() || version.trim().is_empty() {
            continue;
        }
        let coord = format!("{group}:{artifact}:{version}");
        if !seen_coords.insert(coord.clone()) {
            continue;
        }
        if let Some(path) = jar_path(group.trim(), artifact.trim(), version.trim()) {
            if !jars.contains(&path) {
                jars.push(path);
            }
        }
        if jars.len() >= MAX_JARS {
            break;
        }
    }
    if jars.is_empty() {
        return 0;
    }

    // 依赖之间可能相互引用 DTO，新增字段的类型再补一轮查询。
    let mut added = 0usize;
    for round in 0..2 {
        let mut discovered: HashSet<String> = HashSet::new();
        for jar in &jars {
            let Ok(stat) = host::fs::stat(jar) else {
                continue;
            };
            if stat.size > MAX_JAR_BYTES as u64 {
                continue;
            }
            let cache_key = format!("{jar}|{}|{}", stat.size, stat.modified.unwrap_or_default());
            let mut cache = JAR_CACHE.with(|store| store.borrow().get(&cache_key).cloned());
            let mut jar_bytes: Option<Vec<u8>> = None;
            if cache.is_none() {
                let Ok(bytes) = host::fs::read_bytes(jar) else {
                    continue;
                };
                if bytes.is_empty() || bytes.len() > MAX_JAR_BYTES {
                    continue;
                }
                let Some(entries) = zip_entries(&bytes) else {
                    continue;
                };
                let mut index: HashMap<String, Vec<ZipEntry>> = HashMap::new();
                for entry in entries {
                    if !entry.name.ends_with(".class") || entry.name.ends_with("module-info.class")
                    {
                        continue;
                    }
                    let stem = entry.name.trim_end_matches(".class");
                    let simple = stem.rsplit('/').next().unwrap_or(stem);
                    let simple = simple.rsplit('$').next().unwrap_or(simple);
                    index.entry(simple.to_string()).or_default().push(entry);
                }
                cache = Some(JarCache {
                    entries: index,
                    parsed: HashMap::new(),
                });
                jar_bytes = Some(bytes);
            }
            let Some(cache_ref) = cache.as_mut() else {
                continue;
            };
            let wanted_snapshot: Vec<String> = wanted.iter().cloned().collect();
            for simple in wanted_snapshot {
                if let Some(infos) = cache_ref.parsed.get(&simple).cloned() {
                    for info in infos {
                        if classes.contains_key(&info.name) || classes.contains_key(&simple) {
                            continue;
                        }
                        note_class(&info, &mut discovered);
                        classes.insert(info.name.clone(), info);
                        added += 1;
                    }
                    continue;
                }
                let Some(entries) = cache_ref.entries.get(&simple).cloned() else {
                    continue;
                };
                if jar_bytes.is_none() {
                    let Ok(bytes) = host::fs::read_bytes(jar) else {
                        continue;
                    };
                    if bytes.is_empty() || bytes.len() > MAX_JAR_BYTES {
                        continue;
                    }
                    jar_bytes = Some(bytes);
                }
                let bytes = jar_bytes.as_ref().expect("loaded above");
                let mut parsed = Vec::new();
                for entry in entries {
                    let stem = entry.name.trim_end_matches(".class");
                    let readable_name = stem.replace('/', ".").replace('$', ".");
                    if classes.contains_key(&readable_name) || classes.contains_key(&simple) {
                        continue;
                    }
                    let Some(data) = read_zip_entry(bytes, &entry) else {
                        continue;
                    };
                    if let Some(info) = parse_class(&data) {
                        note_class(&info, &mut discovered);
                        parsed.push(info.clone());
                        classes.insert(info.name.clone(), info);
                        added += 1;
                    }
                }
                if !parsed.is_empty() {
                    cache_ref.parsed.insert(simple, parsed);
                }
            }
            if let Some(cache) = cache {
                JAR_CACHE.with(|store| {
                    let mut map = store.borrow_mut();
                    if map.len() >= MAX_CACHED_JARS {
                        map.clear();
                    }
                    map.insert(cache_key, cache);
                });
            }
        }
        discovered.retain(|name| !wanted.contains(name) && !is_builtin(name));
        if discovered.is_empty() || round == 1 {
            break;
        }
        wanted.extend(discovered);
    }
    added
}

/// 记录 DTO 字段里引用的类型，供下一轮查找跨依赖 DTO。
fn note_class(info: &ClassInfo, discovered: &mut HashSet<String>) {
    for field in &info.fields {
        collect_type_names(&field.ty, discovered);
    }
    if let Some(parent) = &info.parent {
        if let Some(name) = parent.rsplit('.').next() {
            discovered.insert(name.to_string());
        }
    }
}

/// 从项目的 pom / Gradle 文件抽取直接依赖坐标，作为宿主模型未就绪时的兜底。
fn read_build_coordinates(project: &Project) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    // 根目录构建文件直接读，避免 `**/pom.xml` 不匹配根文件时漏掉依赖。
    for (name, is_pom) in [
        ("pom.xml", true),
        ("build.gradle", false),
        ("build.gradle.kts", false),
    ] {
        let Ok(text) = project.read_file(name) else {
            continue;
        };
        if is_pom {
            parse_pom_dependencies(&text, &mut out);
        } else {
            parse_gradle_dependencies(&text, &mut out);
        }
    }
    for pattern in ["**/pom.xml", "**/build.gradle", "**/build.gradle.kts"] {
        let Ok(files) = project.find_files(pattern, 60) else {
            continue;
        };
        for file in files {
            if matches!(
                file.as_str(),
                "pom.xml" | "build.gradle" | "build.gradle.kts"
            ) {
                continue;
            }
            let Ok(text) = project.read_file(&file) else {
                continue;
            };
            if file.ends_with("pom.xml") {
                parse_pom_dependencies(&text, &mut out);
            } else {
                parse_gradle_dependencies(&text, &mut out);
            }
        }
    }
    out
}

fn tag_value(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = block.find(&open)? + open.len();
    let end = block[start..].find(&close)? + start;
    let value = block[start..end].trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn resolve_property(value: &str, props: &HashMap<String, String>) -> String {
    let trimmed = value.trim();
    if let Some(rest) = trimmed.strip_prefix("${") {
        if let Some(key) = rest.strip_suffix('}') {
            return props
                .get(key)
                .cloned()
                .unwrap_or_else(|| trimmed.to_string());
        }
    }
    trimmed.to_string()
}

fn parse_pom_dependencies(text: &str, out: &mut Vec<(String, String, String)>) {
    // 项目 properties 常被依赖版本引用，先把简单键值收起来。
    let mut props = HashMap::new();
    if let Some(start) = text.find("<properties>") {
        let start = start + "<properties>".len();
        if let Some(end) = text[start..].find("</properties>") {
            let body = &text[start..start + end];
            let mut rest = body;
            while let Some(open) = rest.find('<') {
                rest = &rest[open + 1..];
                let Some(close) = rest.find('>') else { break };
                let key = rest[..close].trim();
                if key.is_empty() || key.starts_with('/') || key.starts_with('!') {
                    continue;
                }
                rest = &rest[close + 1..];
                let Some(end_tag) = rest.find("</") else {
                    break;
                };
                let value = rest[..end_tag].trim();
                props.insert(key.to_string(), value.to_string());
                if let Some(after) = rest[end_tag..].find('>') {
                    rest = &rest[end_tag + after + 1..];
                } else {
                    break;
                }
            }
        }
    }
    let mut pos = 0;
    while let Some(rel) = text[pos..].find("<dependency>") {
        let start = pos + rel + "<dependency>".len();
        let Some(end_rel) = text[start..].find("</dependency>") else {
            break;
        };
        let block = &text[start..start + end_rel];
        pos = start + end_rel;
        let group = tag_value(block, "groupId");
        let artifact = tag_value(block, "artifactId");
        let version = tag_value(block, "version");
        if let (Some(group), Some(artifact), Some(version)) = (group, artifact, version) {
            let version = resolve_property(&version, &props);
            if !version.contains("${") {
                out.push((group, artifact, version));
            }
        }
    }
}

fn parse_gradle_dependencies(text: &str, out: &mut Vec<(String, String, String)>) {
    for line in text.lines() {
        let line = line.trim();
        if !(line.starts_with("implementation")
            || line.starts_with("api(")
            || line.starts_with("runtimeOnly")
            || line.starts_with("compileOnly")
            || line.starts_with("implementation(")
            || line.starts_with("api "))
        {
            continue;
        }
        if line.starts_with("test") {
            continue;
        }
        // 优先解析 g:a:v 这种简写
        for quote in ['"', '\''] {
            if let Some(a) = line.find(quote) {
                if let Some(b) = line[a + 1..].find(quote) {
                    let spec = &line[a + 1..a + 1 + b];
                    let parts: Vec<&str> = spec.split(':').collect();
                    if parts.len() >= 3
                        && !parts[0].is_empty()
                        && !parts[1].is_empty()
                        && !parts[2].is_empty()
                    {
                        out.push((parts[0].into(), parts[1].into(), parts[2].into()));
                        break;
                    }
                }
            }
        }
        // 兼容 group: 'x', name: 'y', version: 'z' 写法
        if line.contains("group:") && line.contains("name:") && line.contains("version:") {
            let grab = |key: &str| -> Option<String> {
                let idx = line.find(key)? + key.len();
                let rest = line[idx..].trim_start_matches([':', ' ', '=']);
                let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
                let rest = &rest[1..];
                let end = rest.find(quote)?;
                Some(rest[..end].to_string())
            };
            if let (Some(g), Some(a), Some(v)) = (grab("group"), grab("name"), grab("version")) {
                out.push((g, a, v));
            }
        }
    }
}

fn collect_wanted(apis: &[Api], classes: &HashMap<String, ClassInfo>) -> HashSet<String> {
    let mut out = HashSet::new();
    for api in apis {
        for param in &api.params {
            if param.kind == ParamKind::Body {
                collect_type_names(&param.ty, &mut out);
            }
        }
        collect_type_names(&api.returns, &mut out);
    }
    for info in classes.values() {
        for field in &info.fields {
            collect_type_names(&field.ty, &mut out);
        }
        if let Some(parent) = &info.parent {
            collect_type_names(parent, &mut out);
        }
        for interface in &info.interfaces {
            collect_type_names(interface, &mut out);
        }
    }
    out.retain(|name| !classes.contains_key(name) && !is_builtin(name));
    out
}

/// 从类型表达式中取类名，泛型参数也一并收集。
pub fn collect_type_names(ty: &str, out: &mut HashSet<String>) {
    let mut cur = String::new();
    for ch in ty.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '$' || ch == '.' {
            cur.push(ch);
        } else {
            push_type_token(&cur, out);
            cur.clear();
        }
    }
    push_type_token(&cur, out);
}

fn push_type_token(token: &str, out: &mut HashSet<String>) {
    let token = token.trim().trim_end_matches('?');
    if token.is_empty() {
        return;
    }
    let base = token.rsplit('.').next().unwrap_or(token);
    let base = base.rsplit('$').next().unwrap_or(base);
    if base.is_empty() || is_builtin(base) {
        return;
    }
    if base.chars().next().is_some_and(|c| c.is_uppercase()) {
        out.insert(base.to_string());
    }
}

fn is_builtin(name: &str) -> bool {
    matches!(
        name,
        "String"
            | "Object"
            | "Integer"
            | "Long"
            | "Short"
            | "Byte"
            | "Boolean"
            | "Double"
            | "Float"
            | "Character"
            | "Number"
            | "BigDecimal"
            | "BigInteger"
            | "CharSequence"
            | "List"
            | "Set"
            | "Map"
            | "Collection"
            | "Iterable"
            | "Optional"
            | "Array"
            | "ArrayList"
            | "HashMap"
            | "HashSet"
            | "LinkedList"
            | "Date"
            | "LocalDate"
            | "LocalDateTime"
            | "Instant"
            | "Void"
            | "Class"
            | "Enum"
            | "Record"
            | "Result"
    )
}

fn jar_path(group: &str, artifact: &str, version: &str) -> Option<String> {
    let group_path = group.replace('.', "/");
    let maven = home_path(&format!(
        ".m2/repository/{group_path}/{artifact}/{version}/{artifact}-{version}.jar"
    ));
    if host::fs::stat(&maven).is_ok() {
        return Some(maven);
    }
    // Gradle 缓存多了哈希目录层，按依赖坐标找到唯一 Jar 文件。
    let root = home_path(&format!(
        ".gradle/caches/modules-2/files-2.1/{group}/{artifact}/{version}"
    ));
    let dirs = host::fs::read_dir(&root).ok()?;
    for dir in dirs {
        let sub = format!("{root}/{}", dir.name);
        let Ok(entries) = host::fs::read_dir(&sub) else {
            continue;
        };
        let candidate = entries.into_iter().find(|e| {
            e.name.ends_with(".jar")
                && !e.name.ends_with("-sources.jar")
                && !e.name.ends_with("-javadoc.jar")
        });
        if let Some(entry) = candidate {
            return Some(format!("{sub}/{}", entry.name));
        }
    }
    None
}

/// 宿主提供 HOME 时用绝对路径，否则退回 `~/` 由沙盒展开。
fn home_path(rest: &str) -> String {
    match std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        Ok(home) if !home.trim().is_empty() => {
            format!("{}/{}", home.trim_end_matches(['/', '\\']), rest)
        }
        _ => format!("~/{rest}"),
    }
}

#[derive(Clone, Debug)]
struct ZipEntry {
    name: String,
    method: u16,
    compressed_size: u32,
    uncompressed_size: u32,
    local_offset: u32,
}

fn le16(data: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*data.get(pos)?, *data.get(pos + 1)?]))
}

fn le32(data: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *data.get(pos)?,
        *data.get(pos + 1)?,
        *data.get(pos + 2)?,
        *data.get(pos + 3)?,
    ]))
}

fn be16(data: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*data.get(pos)?, *data.get(pos + 1)?]))
}

/// 只读 ZIP 中央目录；依赖 Jar 通常只有 deflate/store，不需要额外解压器。
fn zip_entries(data: &[u8]) -> Option<Vec<ZipEntry>> {
    if data.len() < 22 {
        return None;
    }
    let scan_start = data.len().saturating_sub(65_557);
    let mut eocd = None;
    for pos in (scan_start..=data.len() - 22).rev() {
        if le32(data, pos) == Some(0x0605_4b50) {
            eocd = Some(pos);
            break;
        }
    }
    let eocd = eocd?;
    let total = le16(data, eocd + 10)? as usize;
    let mut pos = le32(data, eocd + 16)? as usize;
    let mut out = Vec::new();
    for _ in 0..total {
        if le32(data, pos) != Some(0x0201_4b50) {
            break;
        }
        let flags = le16(data, pos + 8)?;
        let method = le16(data, pos + 10)?;
        let compressed_size = le32(data, pos + 20)?;
        let uncompressed_size = le32(data, pos + 24)?;
        let name_len = le16(data, pos + 28)? as usize;
        let extra_len = le16(data, pos + 30)? as usize;
        let comment_len = le16(data, pos + 32)? as usize;
        let local_offset = le32(data, pos + 42)?;
        let name_bytes = data.get(pos + 46..pos + 46 + name_len)?;
        let name = String::from_utf8_lossy(name_bytes).to_string();
        // 加密或 ZIP64 条目直接跳过，不让单条异常拖垮整个扫描。
        if flags & 1 == 0 && compressed_size != u32::MAX && local_offset != u32::MAX {
            out.push(ZipEntry {
                name,
                method,
                compressed_size,
                uncompressed_size,
                local_offset,
            });
        }
        pos += 46 + name_len + extra_len + comment_len;
        if pos >= data.len() {
            break;
        }
    }
    Some(out)
}

fn read_zip_entry(jar: &[u8], entry: &ZipEntry) -> Option<Vec<u8>> {
    let local = entry.local_offset as usize;
    if le32(jar, local) != Some(0x0403_4b50) {
        return None;
    }
    let name_len = le16(jar, local + 26)? as usize;
    let extra_len = le16(jar, local + 28)? as usize;
    let start = local + 30 + name_len + extra_len;
    let end = start.checked_add(entry.compressed_size as usize)?;
    let raw = jar.get(start..end)?;
    let limit = (entry.uncompressed_size as usize).min(8 * 1024 * 1024);
    match entry.method {
        0 => Some(raw[..raw.len().min(limit)].to_vec()),
        8 => {
            let mut out = Vec::new();
            let mut decoder = flate2::read::DeflateDecoder::new(raw);
            let mut buf = [0u8; 16 * 1024];
            loop {
                let n = decoder.read(&mut buf).ok()?;
                if n == 0 {
                    break;
                }
                let take = n.min(limit.saturating_sub(out.len()));
                out.extend_from_slice(&buf[..take]);
                if out.len() >= limit {
                    break;
                }
            }
            Some(out)
        }
        _ => None,
    }
}

#[derive(Debug, Clone)]
enum Cp {
    Utf8(String),
    Class(u16),
    Other,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn u1(&mut self) -> Option<u8> {
        let v = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(v)
    }
    fn u2(&mut self) -> Option<u16> {
        // class 文件采用大端序，和 ZIP 的小端字段不同
        let a = *self.data.get(self.pos)?;
        let b = *self.data.get(self.pos + 1)?;
        self.pos += 2;
        Some(u16::from_be_bytes([a, b]))
    }
    fn u4(&mut self) -> Option<u32> {
        let a = *self.data.get(self.pos)?;
        let b = *self.data.get(self.pos + 1)?;
        let c = *self.data.get(self.pos + 2)?;
        let d = *self.data.get(self.pos + 3)?;
        self.pos += 4;
        Some(u32::from_be_bytes([a, b, c, d]))
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos = self.pos.checked_add(n)?;
        (self.pos <= self.data.len()).then_some(())
    }
}

fn cp_utf8(cp: &[Cp], index: u16) -> Option<String> {
    match cp.get(index as usize)? {
        Cp::Utf8(text) => Some(text.clone()),
        _ => None,
    }
}

fn cp_class(cp: &[Cp], index: u16) -> Option<String> {
    match cp.get(index as usize)? {
        Cp::Class(name) => cp_utf8(cp, *name),
        _ => None,
    }
}

fn parse_class(data: &[u8]) -> Option<ClassInfo> {
    let mut r = Reader { data, pos: 0 };
    if r.u4()? != 0xCAFE_BABE {
        return None;
    }
    r.skip(4)?;
    let cp_count = r.u2()? as usize;
    let mut cp = vec![Cp::Other; cp_count];
    let mut i = 1usize;
    while i < cp_count {
        let tag = r.u1()?;
        cp[i] = match tag {
            1 => {
                let len = r.u2()? as usize;
                let bytes = data.get(r.pos..r.pos + len)?;
                r.skip(len)?;
                Cp::Utf8(String::from_utf8_lossy(bytes).to_string())
            }
            7 | 8 | 16 | 19 | 20 => Cp::Class(r.u2()?),
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => {
                r.skip(4)?;
                Cp::Other
            }
            5 | 6 => {
                r.skip(8)?;
                cp[i] = Cp::Other;
                i += 1;
                Cp::Other
            }
            15 => {
                r.skip(3)?;
                Cp::Other
            }
            _ => return None,
        };
        i += 1;
    }
    r.skip(2)?; // access_flags
    let this_class = r.u2()?;
    let super_class = r.u2()?;
    let raw_name = cp_class(&cp, this_class)?;
    let readable_name = raw_name.replace('/', ".").replace('$', ".");
    let parent = if super_class == 0 {
        None
    } else {
        cp_class(&cp, super_class)
            .map(|p| p.replace('/', ".").replace('$', "."))
            .filter(|p| p != "java.lang.Object")
    };
    let interfaces_count = r.u2()? as usize;
    let mut interfaces = Vec::new();
    for _ in 0..interfaces_count {
        let idx = r.u2()?;
        if let Some(name) = cp_class(&cp, idx) {
            interfaces.push(name.replace('/', ".").replace('$', "."));
        }
    }

    let fields_count = r.u2()? as usize;
    let mut fields = Vec::new();
    for _ in 0..fields_count {
        let access = r.u2()?;
        let name_idx = r.u2()?;
        let desc_idx = r.u2()?;
        let attr_count = r.u2()? as usize;
        let name = cp_utf8(&cp, name_idx)?;
        let desc = cp_utf8(&cp, desc_idx)?;
        let mut signature = None;
        let mut annotations: Vec<(String, String)> = Vec::new();
        let mut has_deprecated = false;
        for _ in 0..attr_count {
            let attr_name = cp_utf8(&cp, r.u2()?)?;
            let len = r.u4()? as usize;
            let end = r.pos + len;
            if end > data.len() {
                return None;
            }
            match attr_name.as_str() {
                "Signature" => {
                    signature = cp_utf8(&cp, r.u2()?);
                }
                "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" => {
                    let count = r.u2()? as usize;
                    for _ in 0..count {
                        if let Some(parsed) = read_annotation(data, &mut r.pos, &cp) {
                            annotations.push(parsed);
                        } else {
                            break;
                        }
                    }
                }
                "Deprecated" => has_deprecated = true,
                _ => {}
            }
            r.pos = end;
        }
        let is_static = access & 0x0008 != 0;
        let is_synthetic = access & 0x1000 != 0;
        if is_static || is_synthetic || name.contains('$') || name == "serialVersionUID" {
            continue;
        }
        let ty = signature
            .and_then(|sig| field_signature_type(&sig))
            .unwrap_or_else(|| descriptor_type(&desc));
        let required = annotations.iter().any(|(ann, _)| {
            ann.ends_with(".NotNull")
                || ann.ends_with(".NotBlank")
                || ann.ends_with(".NotEmpty")
                || ann == "NotNull"
                || ann == "NotBlank"
                || ann == "NotEmpty"
                || ann.ends_with(".Nonnull")
                || ann.ends_with(".Required")
        });
        let deprecated = has_deprecated
            || annotations
                .iter()
                .any(|(ann, _)| ann.ends_with(".Deprecated") || ann == "Deprecated");
        let doc = annotations
            .iter()
            .find(|(_, text)| !text.is_empty())
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
        fields.push(Field {
            name,
            ty,
            doc,
            required,
            deprecated,
        });
    }
    // 跳过方法表，只需要 DTO 字段
    let methods_count = r.u2()? as usize;
    for _ in 0..methods_count {
        r.skip(6)?;
        let attr_count = r.u2()? as usize;
        for _ in 0..attr_count {
            r.skip(2)?;
            let len = r.u4()? as usize;
            r.skip(len)?;
        }
    }
    // 类级注解补齐废弃/忽略信息
    let class_attr_count = r.u2()? as usize;
    let mut deprecated = false;
    for _ in 0..class_attr_count {
        let attr_name = cp_utf8(&cp, r.u2()?)?;
        let len = r.u4()? as usize;
        let end = r.pos + len;
        if end > data.len() {
            return None;
        }
        if attr_name == "Deprecated" {
            deprecated = true;
        }
        r.pos = end;
    }
    let _ = deprecated;
    Some(ClassInfo {
        name: readable_name,
        source_span: None,
        package: String::new(),
        doc: String::new(),
        fields,
        parent,
        interfaces,
        base_paths: Vec::new(),
        methods: Vec::new(),
        method_names: HashSet::new(),
        controller: false,
        is_interface: false,
        ignored: false,
        from_jar: true,
    })
}

/// 读取一个 RuntimeVisibleAnnotations 项，返回注解类型名和 description/value 文本。
fn read_annotation(data: &[u8], pos: &mut usize, cp: &[Cp]) -> Option<(String, String)> {
    let type_idx = be16(data, *pos)?;
    *pos += 2;
    let ann = cp_class_name(cp, type_idx)?;
    let pairs = be16(data, *pos)? as usize;
    *pos += 2;
    let mut text = String::new();
    for _ in 0..pairs {
        let name_idx = be16(data, *pos)?;
        *pos += 2;
        let element_name = cp_utf8(cp, name_idx).unwrap_or_default();
        let (value, next) = read_element_value(data, *pos, cp)?;
        *pos = next;
        if text.is_empty()
            && matches!(
                element_name.as_str(),
                "description" | "value" | "notes" | "summary"
            )
        {
            if let Some(v) = value {
                text = v;
            }
        }
    }
    Some((ann, text))
}

fn read_element_value(data: &[u8], pos: usize, cp: &[Cp]) -> Option<(Option<String>, usize)> {
    let tag = *data.get(pos)?;
    let mut cur = pos + 1;
    match tag {
        b's' => {
            let idx = be16(data, cur)?;
            cur += 2;
            Some((cp_utf8(cp, idx), cur))
        }
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b'c' => {
            cur += 2;
            Some((None, cur))
        }
        b'e' => {
            cur += 4;
            Some((None, cur))
        }
        b'@' => {
            let _ = read_annotation(data, &mut cur, cp)?;
            Some((None, cur))
        }
        b'[' => {
            let count = be16(data, cur)? as usize;
            cur += 2;
            let mut first = None;
            for _ in 0..count {
                let (value, next) = read_element_value(data, cur, cp)?;
                cur = next;
                if first.is_none() {
                    first = value;
                }
            }
            Some((first, cur))
        }
        _ => None,
    }
}

fn cp_class_name(cp: &[Cp], index: u16) -> Option<String> {
    let raw = cp_utf8(cp, index)?;
    Some(
        raw.trim_start_matches('L')
            .trim_end_matches(';')
            .replace('/', "."),
    )
}

fn field_signature_type(sig: &str) -> Option<String> {
    let mut chars = sig.chars().peekable();
    parse_sig_type(&mut chars)
}

fn parse_sig_type(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    let ch = *chars.peek()?;
    match ch {
        '[' => {
            chars.next();
            Some(format!("{}[]", parse_sig_type(chars)?))
        }
        'T' => {
            chars.next();
            let mut name = String::new();
            for c in chars.by_ref() {
                if c == ';' {
                    break;
                }
                name.push(c);
            }
            Some(name)
        }
        'L' => {
            chars.next();
            let mut name = String::new();
            while let Some(&c) = chars.peek() {
                chars.next();
                if c == ';' {
                    break;
                }
                if c == '<' {
                    let mut args = Vec::new();
                    while let Some(&inner) = chars.peek() {
                        if inner == '>' {
                            chars.next();
                            break;
                        }
                        if matches!(inner, '+' | '-' | '*') {
                            chars.next();
                        }
                        if let Some(arg) = parse_sig_type(chars) {
                            args.push(arg);
                        } else {
                            return None;
                        }
                    }
                    name = format!("{}<{}>", name, args.join(","));
                    continue;
                }
                name.push(c);
            }
            Some(name.replace('/', ".").replace('$', "."))
        }
        'B' => {
            chars.next();
            Some("byte".into())
        }
        'C' => {
            chars.next();
            Some("char".into())
        }
        'D' => {
            chars.next();
            Some("double".into())
        }
        'F' => {
            chars.next();
            Some("float".into())
        }
        'I' => {
            chars.next();
            Some("int".into())
        }
        'J' => {
            chars.next();
            Some("long".into())
        }
        'S' => {
            chars.next();
            Some("short".into())
        }
        'Z' => {
            chars.next();
            Some("boolean".into())
        }
        'V' => {
            chars.next();
            Some("void".into())
        }
        _ => None,
    }
}

fn descriptor_type(desc: &str) -> String {
    let mut chars = desc.chars().peekable();
    parse_sig_type(&mut chars).unwrap_or_default()
}

/// 给面板显示依赖 Jar 路径时去掉首尾空白，保持原样。
#[allow(dead_code)]
fn _path_label(path: &str) -> &str {
    path.trim()
}

#[allow(dead_code)]
fn _unused_error(_: Error) {}
