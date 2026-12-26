//! 会話ログから、今エージェントに送られている内容を組み立てる。

mod claude;
mod codex;

use std::io;
use std::path::Path;

use capataz_core::{Context, Harness, IMAGE_TOKENS};
use serde_json::Value;

use crate::disk::open_log;

/// Antigravity と Grok は、何が記録に残るかをまだ確かめていないので `None` を返す。
pub fn read_context(harness: Harness, log: &Path) -> io::Result<Option<Context>> {
    match harness {
        Harness::ClaudeCode => claude::read(open_log(log)?).map(Some),
        Harness::Codex => codex::read(open_log(log)?).map(Some),
        Harness::Agy | Harness::Grok => Ok(None),
    }
}

/// ツールの呼び出しと、その結果。
struct Call {
    id: String,
    title: String,
    input: String,
}

/// 引数を、1つずつ `名前: 値` の行にする。
fn readable(input: &Value) -> String {
    let line = |(name, value): (&String, &Value)| format!("{name}: {}", plain(value));
    match input {
        Value::Object(values) => values.iter().map(line).collect::<Vec<_>>().join("\n"),
        other => plain(other),
    }
}

fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// 文字列か、`text` などの部品の並び。文と、文にならない分の量を返す。
fn body(content: &Value) -> (String, u64) {
    let Value::Array(blocks) = content else {
        return (content.as_str().unwrap_or_default().to_owned(), 0);
    };
    let mut images = 0;
    let texts = blocks.iter().map(|block| match block["text"].as_str() {
        Some(text) => text.to_owned(),
        None => {
            let kind = block["type"].as_str().unwrap_or_default();
            images += u64::from(kind.contains("image"));
            match block["tool_name"].as_str() {
                Some(name) => format!("[{kind}: {name}]"),
                None => format!("[{kind}]"),
            }
        }
    });
    let text = texts.collect::<Vec<_>>().join("\n");
    (text, images * IMAGE_TOKENS)
}

fn title_of(name: &str, detail: Option<&str>) -> String {
    match detail {
        Some(detail) => format!("{name}: {detail}"),
        None => name.to_owned(),
    }
}

/// `<skills_instructions>` のように、文を囲むタグの名前。
fn tag(text: &str) -> Option<&str> {
    let (name, _) = text.trim_start().strip_prefix('<')?.split_once('>')?;
    let is_name = |c: char| c.is_ascii_alphanumeric() || "_- ".contains(c);
    (!name.is_empty() && name.len() <= 40 && name.chars().all(is_name)).then_some(name)
}
