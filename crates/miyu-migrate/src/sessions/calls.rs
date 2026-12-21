//! 一次工具调用写进日志以前收拾成发得出去的样子（施工 MG-24）：接着聊的时候，这些调用要跟着历史一起发给供应商。核心的三家驱动
//! 对参数自己有办法（不是 JSON 对象的一律写成 `{}`），工具名原样发出去，供应商不收的名字会让整个请求被拒，所以名字在这里换。

use serde_json::Value;

/// 供应商收的工具名最多多少个字（OpenAI 的上限，几家里最短的）。
const NAME_CHARS: usize = 64;

/// 名字是空的（旧版的中转、模型编出来的调用）时写的名字。
const UNNAMED: &str = "unnamed_tool";

/// 工具名：供应商只收 `^[a-zA-Z0-9_-]{1,64}$`，别的字符换成 `_`，长的截到 64 个字，空的写 [`UNNAMED`]。合写法的一字不差。
pub fn name(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .take(NAME_CHARS)
        .map(|ch| match ch {
            ch if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') => ch,
            _ => '_',
        })
        .collect();
    if clean.is_empty() {
        return UNNAMED.to_string();
    }
    clean
}

/// 参数原文：是 JSON 对象的一字不差；整串是 JSON 字符串、里面包着一个对象的（有的中转多包了一层）拆出里面那个；空的写 `{}`。
/// 别的（展示转录截断过的、模型写坏的）照旧留着原文给人看，发请求时核心的驱动把它写成 `{}`。
pub fn args(args: &str) -> String {
    if args.trim().is_empty() {
        return "{}".to_string();
    }
    if let Ok(Value::String(inner)) = serde_json::from_str::<Value>(args)
        && matches!(serde_json::from_str::<Value>(&inner), Ok(Value::Object(_)))
    {
        return inner;
    }
    args.to_string()
}

/// 参数里的 `description`（派子代理时给的标题）；没有的是 `None`。
pub fn description(args: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(&self::args(args)).ok()?;
    let title = parsed["description"].as_str()?.trim();
    (!title.is_empty()).then(|| title.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_what_providers_accept() {
        assert_eq!(name("mcp__notes__read-1"), "mcp__notes__read-1");
        assert_eq!(name("notes.read:0"), "notes_read_0");
        assert_eq!(name("读 文件"), "____");
        assert_eq!(name(" "), "unnamed_tool");
        assert_eq!(name(&"长".repeat(80)), "_".repeat(64));
        assert_eq!(name(&"a".repeat(80)).len(), 64);
    }

    #[test]
    fn arguments_stay_objects_and_broken_ones_stay_readable() {
        assert_eq!(args(r#"{ "path": "a" }"#), r#"{ "path": "a" }"#, "一字不差");
        assert_eq!(args(r#""{\"path\":\"a\"}""#), r#"{"path":"a"}"#);
        assert_eq!(args(""), "{}");
        assert_eq!(args(r#"{"path":"a…"#), r#"{"path":"a…"#, "坏的留着原文");
        assert_eq!(args(r#""只是一句话""#), r#""只是一句话""#);
        assert_eq!(args("[1]"), "[1]");
    }

    #[test]
    fn descriptions_come_from_the_arguments() {
        assert_eq!(
            description(r#"{"description":" 查 CI "}"#).as_deref(),
            Some("查 CI")
        );
        assert_eq!(description(r#"{"description":""}"#), None);
        assert_eq!(description("坏的"), None);
    }
}
