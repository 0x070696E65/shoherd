//! 会話ログから、今エージェントに送られている内容を組み立てる。

mod agy;
mod claude;
mod codex;
mod grok;

use std::io;
use std::path::{Path, PathBuf};

use capataz_core::{Context, ContextDraft, Harness, IMAGE_TOKENS, Millis, PartKind};
use serde_json::Value;

use crate::disk::open_log;

pub fn read_context(harness: Harness, log: &Path) -> io::Result<Context> {
    match harness {
        Harness::ClaudeCode => claude::read(open_log(log)?),
        Harness::Codex => codex::read(open_log(log)?),
        Harness::Agy => agy::read(log),
        Harness::Grok => grok::read(log),
    }
}

/// `read_context` が読むファイル。どれかが変われば、内容も変わる。
pub fn context_files(harness: Harness, log: &Path) -> Vec<PathBuf> {
    match harness {
        Harness::ClaudeCode | Harness::Codex => vec![log.to_owned()],
        Harness::Agy => agy::files(log),
        Harness::Grok => grok::files(log),
    }
}

/// ツールの呼び出し。
struct Call {
    id: String,
    title: String,
    input: String,
}

/// 呼び出した順の、ツールの呼び出しと結果。
#[derive(Default)]
struct Calls(Vec<Called>);

struct Called {
    call: Call,
    at: Option<Millis>,
    output: Option<String>,
}

impl Calls {
    fn push(&mut self, call: Call, at: Option<Millis>) {
        let output = None;
        self.0.push(Called { call, at, output });
    }

    fn answer(&mut self, id: &str, output: String) {
        if let Some(called) = self.0.iter_mut().find(|one| one.call.id == id) {
            called.output = Some(output);
        }
    }

    /// 結果に ID が付いていない記録では、呼び出した順に結果が並ぶ。
    fn answer_next(&mut self, output: String) {
        if let Some(called) = self.0.iter_mut().find(|one| one.output.is_none()) {
            called.output = Some(output);
        }
    }

    fn put_in(self, draft: &mut ContextDraft) {
        for Called { call, at, output } in self.0 {
            let text = format!("{}\n\n{}", call.input, output.unwrap_or_default());
            draft.add(PartKind::Results, Some(call.title), at, text.trim_end());
        }
    }
}

/// ツールの説明と、引数の形。
fn add_tool(draft: &mut ContextDraft, name: String, description: &str, schema: &Value) {
    let schema = serde_json::to_string_pretty(schema).unwrap_or_default();
    let text = format!("{description}\n\n{schema}");
    draft.add(PartKind::Tools, Some(name), None, &text);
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

#[cfg(test)]
mod tests {
    use super::*;
    use capataz_core::ContextPart;
    use std::slice;

    /// 画面に並べる順の項目。「メッセージ」は、内訳に置き換える。
    pub fn leaves(context: &Context) -> impl Iterator<Item = &ContextPart> {
        let parts = context.parts.iter();
        parts.flat_map(|part| match &part.parts[..] {
            [] => slice::from_ref(part),
            parts => parts,
        })
    }

    /// ツールの定義を除いた、画面に並べる順の種類、題、中身。
    pub fn shown(context: &Context) -> Vec<(PartKind, &str, &str)> {
        leaves(context)
            .filter(|part| part.kind != PartKind::Tools)
            .flat_map(|part| part.entries.iter().map(|entry| (part.kind, entry)))
            .map(|(kind, entry)| {
                let title = entry.title.as_deref().unwrap_or_default();
                (kind, title, entry.text.as_deref().unwrap_or("読めない"))
            })
            .collect()
    }
}
