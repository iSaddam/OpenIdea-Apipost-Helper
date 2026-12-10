//! 轻量 Spring MVC 源码扫描：不依赖编译器，靠字符级解析拿到接口清单。
//! 之所以自己做而不是调 IDE 语义接口，是因为接口树要在后台事件里跑，
//! 不能弹窗、也不能依赖语言服务器是否就绪。

use std::collections::{HashMap, HashSet};

use openidea_plugin::{Error, Project, Task, TextQuery, host};

/// 参数来源，决定上传到 Apipost 的哪个字段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Path,
    Query,
    Body,
    Header,
    Cookie,
    Form,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub kind: ParamKind,
    pub required: bool,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct Api {
    pub name: String,
    pub method: String,
    pub path: String,
    pub summary: String,
    pub description: String,
    pub params: Vec<Param>,
    pub returns: String,
    pub class_name: String,
    pub package: String,
    pub file: String,
    /// 0 基行号，跳转时直接交给 host。
    pub line: u32,
    pub column: u32,
}

impl Api {
    /// 上传到 Apipost 的接口名：优先用注释首行，否则用方法名。
    pub fn display_name(&self) -> String {
        if self.summary.is_empty() {
            self.name.clone()
        } else {
            self.summary.clone()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Field {
    pub name: String,
    pub ty: String,
    pub doc: String,
}

impl Field {
    /// 示例请求体只收“像数据”的字段。控制器里被 `@Autowired` 注入的
    /// service/mapper 也会被 class_fields 扫到，但它们不是请求数据。
    pub fn is_data(&self) -> bool {
        const NOT_DATA: [&str; 12] = [
            "Service", "Mapper", "Repository", "Manager", "Handler", "Util", "Utils", "Config", "Properties", "Client",
            "Dao", "Controller",
        ];
        let base = self.ty.trim_end_matches('>').rsplit('<').next().unwrap_or(&self.ty);
        !NOT_DATA.iter().any(|s| base.ends_with(s))
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClassInfo {
    pub name: String,
    pub doc: String,
    pub fields: Vec<Field>,
    /// 直接父类名，用来补全分页基类里的字段。
    pub parent: Option<String>,
}

/// 扫描一个文件，返回其中的接口与类字段信息。
pub fn scan_text(file: &str, text: &str) -> (Vec<Api>, Vec<ClassInfo>) {
    let src = Src::new(text);
    let package = src.package_name();
    let mut apis = Vec::new();
    let mut classes = Vec::new();
    src.walk_top(&package, file, &mut apis, &mut classes);
    (apis, classes)
}

struct Ann {
    name: String,
    /// 括号内的原始文本（没有参数时为 None）。
    args: Option<String>,
    start: usize,
}

struct Src {
    c: Vec<char>,
    /// 注释和字符串内容被替换成空格，用于找括号和关键字。
    m: Vec<char>,
}

impl Src {
    fn new(text: &str) -> Self {
        let c: Vec<char> = text.chars().collect();
        let mut m = c.clone();
        let n = c.len();
        let mut i = 0;
        while i < n {
            // 行注释
            if c[i] == '/' && i + 1 < n && c[i + 1] == '/' {
                while i < n && c[i] != '\n' {
                    m[i] = ' ';
                    i += 1;
                }
                continue;
            }
            // 块注释
            if c[i] == '/' && i + 1 < n && c[i + 1] == '*' {
                while i < n {
                    let done = c[i] == '*' && i + 1 < n && c[i + 1] == '/';
                    if c[i] != '\n' {
                        m[i] = ' ';
                    }
                    i += 1;
                    if done {
                        if i < n {
                            m[i] = ' ';
                        }
                        i += 1;
                        break;
                    }
                }
                continue;
            }
            // 字符串：保留引号，内容替换成空格，避免把路径里的括号当结构
            if c[i] == '"' {
                i += 1;
                while i < n {
                    if c[i] == '\\' {
                        m[i] = ' ';
                        i += 1;
                        if i < n {
                            m[i] = ' ';
                            i += 1;
                        }
                        continue;
                    }
                    if c[i] == '"' {
                        i += 1;
                        break;
                    }
                    if c[i] != '\n' {
                        m[i] = ' ';
                    }
                    i += 1;
                }
                continue;
            }
            // 字符字面量
            if c[i] == '\'' {
                i += 1;
                while i < n {
                    if c[i] == '\\' {
                        i += 2;
                        continue;
                    }
                    if c[i] == '\'' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            i += 1;
        }
        Self { c, m }
    }

    fn text(&self, a: usize, b: usize) -> String {
        self.c[a.min(self.c.len())..b.min(self.c.len())].iter().collect()
    }

    fn at(&self, i: usize, pat: &str) -> bool {
        let p: Vec<char> = pat.chars().collect();
        if i + p.len() > self.m.len() {
            return false;
        }
        p.iter().enumerate().all(|(k, ch)| self.m[i + k] == *ch)
    }

    fn find(&self, pat: &str, from: usize) -> Option<usize> {
        let p: Vec<char> = pat.chars().collect();
        if p.is_empty() || from >= self.m.len() {
            return None;
        }
        (from..=self.m.len().saturating_sub(p.len())).find(|&i| p.iter().enumerate().all(|(k, ch)| self.m[i + k] == *ch))
    }

    fn skip_ws(&self, mut i: usize) -> usize {
        while i < self.m.len() && self.m[i].is_whitespace() {
            i += 1;
        }
        i
    }

    fn ident_at(&self, i: usize) -> Option<(String, usize)> {
        if i >= self.m.len() || !is_ident_start(self.m[i]) {
            return None;
        }
        let mut j = i + 1;
        while j < self.m.len() && is_ident_part(self.m[j]) {
            j += 1;
        }
        Some((self.text(i, j), j))
    }

    fn word_at(&self, i: usize) -> Option<(String, usize)> {
        let (w, j) = self.ident_at(i)?;
        if j < self.m.len() && (self.m[j] == '"' || self.m[j] == '\'') {
            return None;
        }
        Some((w, j))
    }

    /// i 指向开括号，返回配对的闭括号位置。
    fn match_close(&self, i: usize) -> Option<usize> {
        let open = *self.m.get(i)?;
        let close = match open {
            '(' => ')',
            '{' => '}',
            '[' => ']',
            '<' => '>',
            _ => return None,
        };
        let mut depth = 0i32;
        for j in i..self.m.len() {
            let ch = self.m[j];
            if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
        }
        None
    }

    fn line_col(&self, i: usize) -> (u32, u32) {
        let mut line = 0u32;
        let mut col = 0u32;
        for k in 0..i.min(self.m.len()) {
            if self.m[k] == '\n' {
                line += 1;
                col = 0;
            } else {
                col += 1;
            }
        }
        (line, col)
    }

    fn package_name(&self) -> String {
        if let Some(p) = self.find("package", 0) {
            let after = self.skip_ws(p + "package".len());
            let end = self.find(";", after).unwrap_or(after);
            return self.text(after, end).trim().to_string();
        }
        String::new()
    }

    /// 类名之后、类体之前如果跟着 `extends Xxx`，返回 Xxx（去掉泛型）。
    fn parent_of(&self, from: usize) -> Option<String> {
        let mut j = from;
        // 只看到第一个 `{` 为止，避免把类体里的 extends 误当父类
        let brace = self.find("{", j)?;
        while j < brace {
            if let Some((w, k)) = self.word_at(j) {
                if w == "extends" {
                    let (name, end) = self.ident_at(self.skip_ws(k))?;
                    // 跳过泛型参数和剩余限定名
                    let mut e = end;
                    while e < brace && (self.m[e] == '.' || self.m[e] == '<') {
                        if self.m[e] == '.' {
                            if let Some((seg, ne)) = self.ident_at(e + 1) {
                                let _ = seg;
                                e = ne;
                            } else {
                                break;
                            }
                        } else {
                            e = self.match_close(e).map(|c| c + 1).unwrap_or(e + 1);
                        }
                    }
                    return Some(name);
                }
                j = k;
            } else {
                j += 1;
            }
        }
        None
    }

    /// 解析 `@Foo(...)`，返回注解名（去掉包名）、参数文本和结束位置。
    fn annotation_at(&self, i: usize) -> Option<(String, Option<String>, usize)> {
        if self.m.get(i) != Some(&'@') {
            return None;
        }
        let (mut name, mut j) = self.ident_at(i + 1)?;
        while j < self.m.len() && self.m[j] == '.' {
            let (seg, k) = self.ident_at(j + 1)?;
            name = seg;
            j = k;
        }
        let k = self.skip_ws(j);
        if self.m.get(k) == Some(&'(') {
            let close = self.match_close(k)?;
            return Some((name, Some(self.text(k + 1, close)), close + 1));
        }
        Some((name, None, j))
    }

    /// 从位置 i 往前找紧邻的 JavaDoc。
    fn doc_before(&self, i: usize) -> String {
        let mut k = i;
        while k > 0 && self.c[k - 1].is_whitespace() {
            k -= 1;
        }
        if k < 2 || self.c[k - 1] != '/' || self.c[k - 2] != '*' {
            return String::new();
        }
        // k 是 `*/` 之后的位置，往回找 `/**`。之前找的是 `*/`，
        // 结果会跨到上一个注释，把中间的字段声明一起当成注释内容。
        let end = k;
        let mut start = None;
        let mut j = end.saturating_sub(1);
        while j >= 1 {
            if self.c[j - 1] == '/' && self.c[j] == '*' && j + 1 < end && self.c[j + 1] == '*' {
                start = Some(j - 1);
                break;
            }
            j -= 1;
        }
        let Some(start) = start else { return String::new() };
        let raw: String = self.c[start..end].iter().collect();
        clean_doc(&raw)
    }

    fn walk_top(&self, package: &str, file: &str, apis: &mut Vec<Api>, classes: &mut Vec<ClassInfo>) {
        let mut i = 0;
        let mut pending: Vec<Ann> = Vec::new();
        while i < self.m.len() {
            i = self.skip_ws(i);
            if i >= self.m.len() {
                break;
            }
            if self.m[i] == '@' {
                match self.annotation_at(i) {
                    Some((name, args, end)) => {
                        pending.push(Ann { name, args, start: i });
                        i = end;
                    }
                    None => i += 1,
                }
                continue;
            }
            if let Some((w, j)) = self.word_at(i) {
                if matches!(w.as_str(), "class" | "interface" | "enum" | "record") {
                    let name = self.ident_at(self.skip_ws(j)).map(|(n, _)| n).unwrap_or_default();
                    if let Some(brace) = self.find("{", j) {
                        if let Some(close) = self.match_close(brace) {
                            let doc = self.doc_before(pending.first().map(|a| a.start).unwrap_or(i));
                            let parent = self.parent_of(j);
                            let info = ClassInfo { name: name.clone(), doc: doc.clone(), fields: Vec::new(), parent };
                            classes.push(info);
                            let is_enum = w == "enum";
                            self.walk_class(package, file, &name, doc, &pending, brace, close, is_enum, apis, classes);
                            i = close + 1;
                            pending.clear();
                            continue;
                        }
                    }
                    i = j;
                    pending.clear();
                    continue;
                }
                // 修饰符不改变“后面跟着类型声明”的事实，继续往后看
                if is_modifier(&w) {
                    i = j;
                    continue;
                }
                // package/import/其他顶层语句
                let semi = self.find(";", j).unwrap_or(usize::MAX);
                let brace = self.find("{", j).unwrap_or(usize::MAX);
                let end = semi.min(brace);
                let end = if end == usize::MAX { self.m.len() } else { end };
                i = end + 1;
                pending.clear();
                continue;
            }
            i += 1;
            pending.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_class(
        &self,
        package: &str,
        file: &str,
        class_name: &str,
        class_doc: String,
        class_anns: &[Ann],
        body_start: usize,
        body_end: usize,
        is_enum: bool,
        apis: &mut Vec<Api>,
        classes: &mut Vec<ClassInfo>,
    ) {
        let is_controller = class_anns.iter().any(|a| matches!(a.name.as_str(), "RestController" | "Controller"));
        let base_path = class_anns
            .iter()
            .find(|a| a.name == "RequestMapping")
            .map(|a| mapping_path(a))
            .unwrap_or_default();

        let mut i = body_start + 1;
        let mut pending: Vec<Ann> = Vec::new();
        while i < body_end {
            i = self.skip_ws(i);
            if i >= body_end {
                break;
            }
            if self.m[i] == '@' {
                match self.annotation_at(i) {
                    Some((name, args, end)) => {
                        pending.push(Ann { name, args, start: i });
                        i = end;
                    }
                    None => i += 1,
                }
                continue;
            }
            if let Some((w, j)) = self.word_at(i) {
                // 嵌套类型不当 Controller 用，但它的字段要收进来：
                // 项目里大量请求体写成 Outer.Inner 形式的静态内部类。
                if matches!(w.as_str(), "class" | "interface" | "enum" | "record") {
                    let inner = self.ident_at(self.skip_ws(j)).map(|(n, _)| n).unwrap_or_default();
                    if let (Some(b), false) = (self.find("{", j), inner.is_empty()) {
                        if let Some(close) = self.match_close(b) {
                            let full = format!("{class_name}.{inner}");
                            let doc = self.doc_before(pending.first().map(|a| a.start).unwrap_or(i));
                            classes.push(ClassInfo {
                                name: full.clone(),
                                doc: doc.clone(),
                                fields: Vec::new(),
                                // 内部类也可能继承基类，按真实 extends 记录，别把外层类当父类
                                parent: self.parent_of(j),
                            });
                            // 递归进去，多层嵌套和嵌套里的继承都能拿到
                            self.walk_class(
                                package,
                                file,
                                &full,
                                doc,
                                &pending,
                                b,
                                close,
                                w == "enum",
                                apis,
                                classes,
                            );
                            i = close + 1;
                            pending.clear();
                            continue;
                        }
                    }
                    i = j;
                    pending.clear();
                    continue;
                }
                if is_modifier(&w) {
                    i = j;
                    continue;
                }
            }
            // 找签名里的第一个左括号
            let mut j = i;
            let mut paren = None;
            while j < body_end {
                match self.m[j] {
                    '(' => {
                        paren = Some(j);
                        break;
                    }
                    ';' | '{' | '}' => break,
                    _ => j += 1,
                }
            }
            let Some(p) = paren else {
                // 字段或块：跳到语句结束
                let end = self.find(";", j).unwrap_or(j);
                let brace = self.find("{", j).unwrap_or(usize::MAX);
                i = if brace < end { self.match_close(brace).map(|c| c + 1).unwrap_or(brace + 1) } else { end + 1 };
                pending.clear();
                continue;
            };
            let Some(close) = self.match_close(p) else {
                i = p + 1;
                pending.clear();
                continue;
            };
            let after = self.skip_ws(close + 1);
            let is_method = self.m.get(after) == Some(&'{')
                || self.m.get(after) == Some(&';')
                || self.at(after, "throws");
            if !is_method {
                i = close + 1;
                pending.clear();
                continue;
            }

            let name_start = {
                let mut k = p;
                while k > i && (self.m[k - 1].is_whitespace()) {
                    k -= 1;
                }
                let mut e = k;
                while e > i && is_ident_part(self.m[e - 1]) {
                    e -= 1;
                }
                e
            };
            let method_name = self.text(name_start, {
                let mut k = name_start;
                while k < p && is_ident_part(self.m[k]) {
                    k += 1;
                }
                k
            });

            if is_controller && !method_name.is_empty() {
                if let Some((http, sub_path)) = mapping_of(&pending) {
                    let doc = self.doc_before(pending.first().map(|a| a.start).unwrap_or(i));
                    let (line, column) = self.line_col(pending.first().map(|a| a.start).unwrap_or(i));
                    let return_type = self.return_type(i, name_start);
                    let params = self.params_text(p + 1, close);
                    let mut full = join_path(&base_path, &sub_path);
                    if full.is_empty() {
                        full = "/".into();
                    }
                    apis.push(Api {
                        name: method_name.clone(),
                        method: http,
                        path: full,
                        summary: doc_summary(&doc),
                        description: doc,
                        params,
                        returns: return_type,
                        class_name: class_name.into(),
                        package: package.into(),
                        file: file.into(),
                        line,
                        column,
                    });
                }
            }

            if self.m.get(after) == Some(&'{') {
                i = self.match_close(after).map(|c| c + 1).unwrap_or(after + 1);
            } else {
                i = after + 1;
            }
            pending.clear();
        }

        // 记录字段，供生成请求/响应示例用
        if !is_enum {
            if let Some(info) = classes.iter_mut().find(|c| c.name == class_name && c.doc == class_doc) {
            info.fields = self.class_fields(body_start, body_end);
        }
        }
    }

    fn class_fields(&self, body_start: usize, body_end: usize) -> Vec<Field> {
        let mut out = Vec::new();
        let mut i = body_start + 1;
        while i < body_end {
            i = self.skip_ws(i);
            if i >= body_end {
                break;
            }
            if self.m[i] == '@' {
                i = self.annotation_at(i).map(|(_, _, e)| e).unwrap_or(i + 1);
                continue;
            }
            let mut j = i;
            let mut stop = None;
            while j < body_end {
                match self.m[j] {
                    ';' | '{' | '}' => {
                        stop = Some(j);
                        break;
                    }
                    _ => j += 1,
                }
            }
            let Some(stop) = stop else { break };
            if self.m[stop] == ';' {
                let decl = self.text(i, stop);
                if let Some(f) = parse_field(&decl, &self.doc_before(i)) {
                    out.push(f);
                }
                i = stop + 1;
            } else {
                i = self.match_close(stop).map(|c| c + 1).unwrap_or(stop + 1);
            }
        }
        out
    }

    fn return_type(&self, start: usize, name_start: usize) -> String {
        let raw = self.text(start, name_start);
        let mut t = raw.trim();
        loop {
            let before = t;
            for m in ["public", "private", "protected", "static", "final", "abstract", "synchronized", "native", "default"] {
                if let Some(rest) = t.strip_prefix(m) {
                    if rest.starts_with(char::is_whitespace) {
                        t = rest.trim_start();
                    }
                }
            }
            if t == before {
                break;
            }
        }
        t.trim().to_string()
    }

    fn params_text(&self, start: usize, end: usize) -> Vec<Param> {
        let text = self.text(start, end);
        let mut out = Vec::new();
        for raw in split_top(&text, ',') {
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            if let Some(p) = parse_param(raw) {
                out.push(p);
            }
        }
        out
    }
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_' || ch == '$'
}

fn is_ident_part(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

/// 顶层 `public final class` 这类修饰符要先跳过，否则会被当成语句直接跳到分号，
/// 把整个类体漏掉。
fn is_modifier(word: &str) -> bool {
    matches!(
        word,
        "public" | "private" | "protected" | "static" | "final" | "abstract" | "sealed" | "non-sealed" | "strictfp"
    )
}

/// 按顶层分隔符切分，忽略尖括号、圆括号和方括号里的内容。
fn split_top(text: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escape = false;
    for ch in text.chars() {
        if in_str {
            buf.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_str = true;
                buf.push(ch);
            }
            '(' | '[' | '<' | '{' => {
                depth += 1;
                buf.push(ch);
            }
            ')' | ']' | '>' | '}' => {
                depth -= 1;
                buf.push(ch);
            }
            c if c == sep && depth == 0 => {
                out.push(std::mem::take(&mut buf));
            }
            c => buf.push(c),
        }
    }
    if !buf.trim().is_empty() {
        out.push(buf);
    }
    out
}

fn mapping_of(anns: &[Ann]) -> Option<(String, String)> {
    for a in anns {
        let m = match a.name.as_str() {
            "GetMapping" => "GET",
            "PostMapping" => "POST",
            "PutMapping" => "PUT",
            "DeleteMapping" => "DELETE",
            "PatchMapping" => "PATCH",
            "RequestMapping" => request_method(a),
            _ => continue,
        };
        return Some((m.into(), mapping_path(a)));
    }
    None
}

fn request_method(a: &Ann) -> &'static str {
    let Some(args) = &a.args else { return "GET" };
    for m in ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"] {
        if args.contains(&format!("RequestMethod.{m}")) {
            return m;
        }
    }
    "GET"
}

/// 取 `value = "..."` / `path = "..."`，没有就用第一个字符串字面量。
fn mapping_path(a: &Ann) -> String {
    let Some(args) = &a.args else { return String::new() };
    let strings = string_literals(args);
    let lower = args.to_ascii_lowercase();
    for key in ["value", "path"] {
        if let Some(pos) = lower.find(key) {
            let after = &args[pos + key.len()..];
            if let Some(eq) = after.find('=') {
                let tail = &after[eq + 1..];
                if let Some(s) = string_literals(tail).first() {
                    return s.clone();
                }
            }
        }
    }
    strings.into_iter().next().unwrap_or_default()
}

fn string_literals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut escape = false;
    for ch in text.chars() {
        match &mut cur {
            Some(buf) => {
                if escape {
                    buf.push(ch);
                    escape = false;
                } else if ch == '\\' {
                    escape = true;
                } else if ch == '"' {
                    out.push(std::mem::take(buf));
                    cur = None;
                } else {
                    buf.push(ch);
                }
            }
            None => {
                if ch == '"' {
                    cur = Some(String::new());
                }
            }
        }
    }
    out
}

fn join_path(base: &str, sub: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for p in [base, sub] {
        for seg in p.split('/') {
            if !seg.is_empty() {
                parts.push(seg.to_string());
            }
        }
    }
    format!("/{}", parts.join("/"))
}

fn clean_doc(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        let mut l = line.trim();
        if let Some(rest) = l.strip_prefix("/**") {
            l = rest.trim();
        }
        if let Some(rest) = l.strip_suffix("*/") {
            l = rest.trim();
        }
        l = l.trim_start_matches('*').trim();
        if !l.is_empty() {
            lines.push(l.to_string());
        }
    }
    lines.join("\n")
}

fn doc_summary(doc: &str) -> String {
    doc.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('@'))
        .unwrap_or("")
        .to_string()
}

fn parse_param(raw: &str) -> Option<Param> {
    let mut rest = raw.trim();
    let mut kind = ParamKind::Query;
    let mut required = true;
    let mut description = String::new();
    let mut explicit_name: Option<String> = None;

    // 逐个吃掉参数前的注解
    loop {
        rest = rest.trim_start();
        let Some(after_at) = rest.strip_prefix('@') else { break };
        let name_len = after_at.find(|c: char| !is_ident_part(c) && c != '.').unwrap_or(after_at.len());
        let ann_name = after_at[..name_len].rsplit('.').next().unwrap_or("").to_string();
        rest = &after_at[name_len..];
        let mut args = None;
        if rest.trim_start().starts_with('(') {
            let s = rest.trim_start();
            let mut depth = 0i32;
            let mut end = s.len();
            for (i, ch) in s.char_indices() {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
            }
            args = Some(s[1..end.saturating_sub(1)].to_string());
            rest = &s[end..];
        }
        match ann_name.as_str() {
            "PathVariable" => kind = ParamKind::Path,
            "RequestParam" => kind = ParamKind::Query,
            "RequestBody" => {
                kind = ParamKind::Body;
                required = !args.as_deref().is_some_and(|a| a.contains("required = false"));
            }
            "RequestHeader" => kind = ParamKind::Header,
            "CookieValue" => kind = ParamKind::Cookie,
            "RequestPart" | "ModelAttribute" => kind = ParamKind::Form,
            _ => {}
        }
        if let Some(a) = &args {
            if a.contains("required = false") || a.contains("required=false") {
                required = false;
            }
            explicit_name = annotation_name(a).or(explicit_name);
        }
    }

    // 去掉 final 和类型注解
    rest = rest.trim_start();
    if let Some(r) = rest.strip_prefix("final") {
        rest = r.trim_start();
    }
    let text = rest.trim();
    if text.is_empty() {
        return None;
    }
    // 最后一个标识符是参数名
    let chars: Vec<char> = text.chars().collect();
    let mut end = chars.len();
    while end > 0 && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_ident_part(chars[start - 1]) {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let inferred: String = chars[start..end].iter().collect();
    let ty: String = chars[..start].iter().collect();
    let name = explicit_name.unwrap_or(inferred);
    // 框架注入的参数不是请求数据，生成出来只会是噪音
    if is_framework_type(ty.trim()) {
        return None;
    }
    if kind == ParamKind::Body {
        description = ty.trim().to_string();
    }
    Some(Param { name, ty: ty.trim().to_string(), kind, required, description })
}

fn is_framework_type(ty: &str) -> bool {
    const SKIP: [&str; 24] = [
        "HttpServletRequest",
        "HttpServletResponse",
        "HttpSession",
        "Model",
        "ModelMap",
        "ModelAndView",
        "BindingResult",
        "Errors",
        "Principal",
        "Authentication",
        "Locale",
        "TimeZone",
        "InputStream",
        "OutputStream",
        "Reader",
        "Writer",
        "UriComponentsBuilder",
        "RedirectAttributes",
        "SessionStatus",
        "WebRequest",
        "NativeWebRequest",
        "ServerHttpRequest",
        "ServerHttpResponse",
        "HttpHeaders",
    ];
    let base = ty.trim_end_matches('>').rsplit('<').next().unwrap_or(ty);
    SKIP.contains(&base)
}

/// 取注解里的显式名字。只有位置参数（`@RequestParam("id")`）或
/// `value=` / `name=` 才算名字；`defaultValue = "false"` 这类不能当参数名，
/// 否则会把 boolean 参数命名成 "false"。
fn annotation_name(args: &str) -> Option<String> {
    let named = |key: &str| -> Option<String> {
        let mut from = 0;
        while let Some(pos) = args[from..].find(key) {
            let at = from + pos;
            let before_ok = at == 0 || !is_ident_part(args[..at].chars().next_back()?);
            let after = &args[at + key.len()..];
            let after_ok = after.trim_start().starts_with('=');
            if before_ok && after_ok {
                let eq = after.find('=')?;
                return string_literals(&after[eq + 1..]).into_iter().next();
            }
            from = at + key.len();
        }
        None
    };
    named("value").or_else(|| named("name")).or_else(|| {
        // 位置参数：第一个 `=` 之前如果有字符串，就是名字
        let head = args.split('=').next().unwrap_or("");
        string_literals(head).into_iter().next()
    })
}

fn parse_field(decl: &str, doc: &str) -> Option<Field> {
    let mut t = decl.trim();
    // 跳过注解
    loop {
        t = t.trim_start();
        if !t.starts_with('@') {
            break;
        }
        let after = &t[1..];
        let n = after.find(|c: char| !is_ident_part(c) && c != '.').unwrap_or(after.len());
        t = &after[n..];
        t = t.trim_start();
        if t.starts_with('(') {
            let mut depth = 0i32;
            let mut end = t.len();
            for (i, ch) in t.char_indices() {
                if ch == '(' {
                    depth += 1;
                } else if ch == ')' {
                    depth -= 1;
                    if depth == 0 {
                        end = i + 1;
                        break;
                    }
                }
            }
            t = &t[end..];
        }
    }
    let mut parts = t.split_whitespace();
    // Lombok 构造注入的依赖几乎都写成 `private final XxxService`，
    // 当成 DTO 字段会把接口示例撑成一堆无关的 service。
    if parts.clone().any(|p| p == "final") {
        return None;
    }
    let mut ty = String::new();
    let mut name = String::new();
    for p in parts.by_ref() {
        if matches!(p, "public" | "private" | "protected" | "static" | "final" | "transient" | "volatile") {
            continue;
        }
        ty = p.to_string();
        break;
    }
    for p in parts {
        if p.starts_with('=') {
            break;
        }
        name = p.trim_end_matches(';').to_string();
        if !name.is_empty() {
            break;
        }
    }
    if ty.is_empty() || name.is_empty() || name.contains('(') {
        return None;
    }
    Some(Field { name, ty, doc: doc_summary(doc) })
}

/// 扫描整个项目（Java 源文件），返回接口和 DTO 字段表。
/// 只按注解找 Controller，不再遍历全部 Java 文件：几千个文件逐个读会超出
/// 单次调用预算，而 Controller 通常只占十分之一。
pub struct ScanOutcome {
    pub apis: Vec<Api>,
    pub classes: HashMap<String, ClassInfo>,
    /// 命中的 Controller 文件数，用于在界面上说明扫描范围。
    pub files: usize,
    /// 文本检索触顶，说明项目大到可能有遗漏。
    pub limit_hit: bool,
}

/// 类级注解；`\b` 保证不会误伤 `@ControllerAdvice`。
fn controller_query() -> TextQuery {
    TextQuery {
        pattern: r"@(RestController|Controller)\b".into(),
        regex: true,
        case_sensitive: true,
        include: vec!["*.java".into()],
        ..Default::default()
    }
}

/// 按类名批量找 DTO 声明；正则长度有上限，所以一次只查一批。
/// 只匹配简单类名：`FirewallForms.Query` 的声明行写的是 `class Query`。
fn class_query(names: &[String]) -> TextQuery {
    TextQuery {
        pattern: format!(r"\b(?:class|record)\s+({})\b", names.join("|")),
        regex: true,
        case_sensitive: true,
        include: vec!["*.java".into()],
        ..Default::default()
    }
}

/// 去掉外层限定名，只留最后一段，用于反查声明。
fn simple_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// 请求体真正要展开的类型名：`Result<UserVO>` 取 `UserVO`，`UserVO` 原样返回。
fn body_type_name(api: &Api) -> Option<String> {
    let body = api.params.iter().find(|p| p.kind == ParamKind::Body)?;
    let ty = body.ty.trim();
    let name = ty.split('<').nth(1).and_then(|s| s.split('>').next()).unwrap_or(ty);
    let name = name.trim().trim_end_matches("[]").to_string();
    if name.is_empty() || name.contains(' ') { None } else { Some(name) }
}

/// 扫描给定文件。单独拆出来，便于增量更新复用同一套解析逻辑。
pub fn scan_files(
    project: &Project,
    files: &[String],
    task: Option<&Task>,
) -> (Vec<Api>, HashMap<String, ClassInfo>) {
    let mut apis = Vec::new();
    let mut classes = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        if let Some(t) = task {
            if t.is_cancelled() {
                break;
            }
            // 报告进度会续期调用预算，长项目也能扫完
            t.report(i as u32, Some(files.len() as u32), Some(f));
        }
        // 单个文件读失败（编码、权限）不影响整体扫描
        let Ok(text) = project.read_file(&f) else { continue };
        let (a, c) = scan_text(&f, &text);
        apis.extend(a);
        for info in c {
            classes.insert(info.name.clone(), info);
        }
    }
    (apis, classes)
}

/// 补全请求体 DTO 与分页基类：按类名反查声明位置，最多追三轮继承。
fn resolve_classes(
    project: &Project,
    apis: &[Api],
    classes: &mut HashMap<String, ClassInfo>,
    limit_hit: &mut bool,
) -> Result<(), Error> {
    for _ in 0..3 {
        let mut wanted: Vec<String> = Vec::new();
        let mut push = |name: &str| {
            let simple = simple_name(name);
            if find_class(classes, name).is_some() || wanted.iter().any(|w| w == simple) {
                return;
            }
            wanted.push(simple.to_string());
        };
        for api in apis {
            if let Some(ty) = body_type_name(api) {
                push(&ty);
            }
        }
        for info in classes.values() {
            if let Some(parent) = &info.parent {
                push(parent);
            }
        }
        if wanted.is_empty() {
            break;
        }
        // 400 个类名拼进正则约 4KB，远低于 16KB 的查询上限
        wanted.truncate(400);
        let found = project.search_text(&class_query(&wanted), 2_000)?;
        *limit_hit |= found.limit_hit;
        let mut seen = HashSet::new();
        for m in found.matches {
            let path = m.location.path;
            if !seen.insert(path.clone()) {
                continue;
            }
            let Ok(text) = project.read_file(&path) else { continue };
            let (_, found_classes) = scan_text(&path, &text);
            for info in found_classes {
                classes.entry(info.name.clone()).or_insert(info);
            }
        }
    }
    Ok(())
}

/// 扫描整个项目，返回接口和 DTO 字段表。
pub fn scan_project(project: &Project, max_files: usize) -> Result<ScanOutcome, Error> {
    let task = host::begin_task("Apipost: 扫描 Spring 接口", true);
    task.report(0, None, Some("正在查找 Controller…"));

    let mut files: Vec<String> = Vec::new();
    let mut limit_hit = false;
    if let Ok(found) = project.search_text(&controller_query(), 10_000) {
        let mut seen = HashSet::new();
        for m in &found.matches {
            if seen.insert(m.location.path.clone()) {
                files.push(m.location.path.clone());
            }
        }
        limit_hit = found.limit_hit;
    }
    // 检索不可用或索引还没建好时结果是空的，这时退回遍历：
    // 上限压到能扫完的量级，宁可慢一点也不能让接口树空着。
    if files.is_empty() {
        let cap = max_files.min(3_000);
        let all = project.find_files("**/*.java", cap as u32)?;
        limit_hit = all.len() >= cap;
        files = all;
    }
    // 命中数超上限时先截断，宁可少扫也不要卡死整个调用
    let truncated = files.len() > max_files;
    files.truncate(max_files);

    let (mut apis, mut classes) = scan_files(project, &files, Some(&task));
    limit_hit |= truncated;
    task.report(0, None, Some("正在解析请求体字段…"));
    resolve_classes(project, &apis, &mut classes, &mut limit_hit)?;

    apis.sort_by(|a, b| a.class_name.cmp(&b.class_name).then(a.path.cmp(&b.path)));
    Ok(ScanOutcome { apis, classes, files: files.len(), limit_hit })
}

/// 类名可能在源码里写成 `Query`、也可能被引用成 `FirewallForms.Query`，
/// 两种键都要能查到，否则内部类继承来的字段会整段丢掉。
fn find_class<'a>(classes: &'a HashMap<String, ClassInfo>, name: &str) -> Option<&'a ClassInfo> {
    if let Some(info) = classes.get(name) {
        return Some(info);
    }
    let simple = simple_name(name);
    classes.get(simple).or_else(|| {
        let suffix = format!(".{simple}");
        classes.iter().find(|(k, _)| k.ends_with(&suffix)).map(|(_, v)| v)
    })
}

/// 接口 `@RequestBody` 参数对应的数据字段；类型在项目里找不到时返回空。
pub fn body_fields<'a>(api: &Api, classes: &'a HashMap<String, ClassInfo>) -> Vec<&'a Field> {
    let Some(body) = api.params.iter().find(|p| p.kind == ParamKind::Body) else { return Vec::new() };
    let ty = body.ty.trim();
    // 去掉 List<X> / Result<X> 之类的外层，尽量拿到真正的字段类
    let inner = ty.split('<').nth(1).and_then(|s| s.split('>').next()).unwrap_or(ty);
    let info = find_class(classes, inner).or_else(|| find_class(classes, ty));
    let Some(info) = info else { return Vec::new() };
    let mut out: Vec<&Field> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cur = Some(info);
    // 分页基类常把 pageNum/pageSize 放在父类里，最多向上追三层防止循环继承
    while let Some(c) = cur {
        if !seen.insert(c.name.as_str()) {
            break;
        }
        for f in &c.fields {
            if f.is_data() && !out.iter().any(|x| x.name == f.name) {
                out.push(f);
            }
        }
        cur = c.parent.as_ref().and_then(|p| find_class(classes, p));
    }
    out
}
