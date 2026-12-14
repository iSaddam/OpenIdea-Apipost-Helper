//! 参数命名规则：和官方插件一致，用规则把 Java 参数名转成上传到 Apipost 的键名。
//! 官方基于 Guava 的 CaseFormat，这里按同样的边界规则手写，避免引入依赖。

/// 规则枚举，取值与官方插件的 `NamingRuleEnum` 对应。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Keep,
    Camel,
    Snake,
    Pascal,
    Flat,
    Upper,
    Macro,
    Title,
}

impl Rule {
    /// 设置里的字符串转成规则；无法识别时保持原样。
    pub fn parse(value: &str) -> Option<Rule> {
        match value.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "keep" | "keep_intact" => Some(Rule::Keep),
            "camel" | "camel_case" => Some(Rule::Camel),
            "snake" | "snake_case" => Some(Rule::Snake),
            "pascal" | "pascal_case" => Some(Rule::Pascal),
            "flat" | "flat_case" => Some(Rule::Flat),
            "upper" | "upper_case" => Some(Rule::Upper),
            "macro" | "macro_case" => Some(Rule::Macro),
            "title" | "title_case" => Some(Rule::Title),
            _ => None,
        }
    }

    /// 设置页展示用的名称，和官方插件的中文描述一致。
    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            Rule::Keep => "保持原样",
            Rule::Camel => "小驼峰",
            Rule::Snake => "下划线",
            Rule::Pascal => "大驼峰",
            Rule::Flat => "扁平",
            Rule::Upper => "大写",
            Rule::Macro => "宏",
            Rule::Title => "标题",
        }
    }

    /// 按规则转换一个名字。
    pub fn apply(&self, name: &str) -> String {
        match self {
            Rule::Keep => name.to_string(),
            Rule::Camel => words(name).iter().map(|w| lower_first(w)).collect(),
            Rule::Pascal => words(name).iter().map(|w| upper_first(w)).collect(),
            Rule::Snake => words(name).join("_").to_lowercase(),
            Rule::Macro => words(name).join("_").to_uppercase(),
            Rule::Flat => words(name).join("").to_lowercase(),
            Rule::Upper => name.to_uppercase(),
            Rule::Title => words(name)
                .iter()
                .map(|w| {
                    let mut chars = w.chars();
                    match chars.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

/// 拆词：识别驼峰、下划线、连字符和空白，边界与 Guava CaseFormat 一致。
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in name.chars() {
        if ch == '_' || ch == '-' || ch == ' ' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        cur.push(ch);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn lower_first(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn upper_first(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
