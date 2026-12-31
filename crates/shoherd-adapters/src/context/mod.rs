//! 会話ログから、今エージェントに送られている内容を組み立てる。

pub(crate) mod agy;
pub(crate) mod claude;
pub(crate) mod codex;
mod grok;
mod opencode;

use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;
use shoherd_core::{
    Author, Context, ContextDraft, Harness, IMAGE_TOKENS, Millis, PartKind, Remark,
};

use crate::disk::open_log;

pub fn read_context(harness: Harness, log: &Path) -> io::Result<Context> {
    match harness {
        Harness::ClaudeCode => claude::read(open_log(log)?),
        Harness::Codex => codex::read(open_log(log)?),
        Harness::Agy => agy::read(log),
        Harness::Grok => grok::read(log),
        Harness::OpenCode => opencode::read(log),
    }
}

/// 会話の始めから終わりまでの発言。
///
/// `read_context` と違い、圧縮して送られなくなったものも含む。ツールの呼び出しと結果は含まない。
pub fn read_remarks(harness: Harness, log: &Path) -> io::Result<Vec<Remark>> {
    let mut remarks = match harness {
        Harness::ClaudeCode => claude::remarks(open_log(log)?),
        Harness::Codex => codex::remarks(open_log(log)?),
        Harness::Agy => agy::remarks(log),
        Harness::Grok => crate::grok::remarks(log),
        Harness::OpenCode => opencode::remarks(log),
    }?;
    remarks.retain(|remark| !remark.text.is_empty());
    Ok(remarks)
}

/// `read_context` が読むファイル。どれかが変われば、内容も変わる。
pub fn context_files(harness: Harness, log: &Path) -> Vec<PathBuf> {
    match harness {
        Harness::ClaudeCode | Harness::Codex => vec![log.to_owned()],
        Harness::Agy => agy::files(log),
        Harness::Grok => grok::files(log),
        Harness::OpenCode => opencode::files(log),
    }
}

/// ツールの呼び出し。
pub(crate) struct Call {
    pub id: String,
    pub title: String,
    pub input: String,
}

/// 利用者の側から送った文の一部。
pub(crate) struct Said {
    /// 利用者が書いたものか、足されたものか
    pub is_own: bool,
    pub title: Option<String>,
    pub text: String,
}

impl Said {
    pub fn own(text: &str) -> Self {
        Self {
            is_own: true,
            title: None,
            text: text.to_owned(),
        }
    }

    pub fn added(title: Option<&str>, text: &str) -> Self {
        Self {
            is_own: false,
            title: title.map(str::to_owned),
            text: text.to_owned(),
        }
    }

    fn put_in(self, at: Option<Millis>, draft: &mut ContextDraft) {
        if self.is_own {
            draft.add_remark(Author::User, None, at, &self.text);
        } else {
            draft.add(PartKind::Added, self.title, at, &self.text);
        }
    }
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
pub(crate) fn readable(input: &Value) -> String {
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
pub(crate) fn body(content: &Value) -> (String, u64) {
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

pub(crate) fn title_of(name: &str, detail: Option<&str>) -> String {
    match detail {
        Some(detail) => format!("{name}: {detail}"),
        None => name.to_owned(),
    }
}

/// `<skills_instructions>` のように、文を囲むタグの名前。
pub(crate) fn tag(text: &str) -> Option<&str> {
    let (name, _) = text.trim_start().strip_prefix('<')?.split_once('>')?;
    let is_name = |c: char| c.is_ascii_alphanumeric() || "_- ".contains(c);
    (!name.is_empty() && name.len() <= 40 && name.chars().all(is_name)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use shoherd_core::ContextPart;
    use std::{fs, slice};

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

    fn said(remarks: &[Remark]) -> Vec<(Author, Option<Millis>, &str)> {
        let remarks = remarks.iter();
        remarks
            .map(|one| (one.author, one.at, one.text.as_str()))
            .collect()
    }

    const AT: Millis = 1_798_074_000_000;

    fn read(harness: Harness, name: &str, rows: &[Value]) -> Vec<Remark> {
        let dir = tempfile::tempdir().unwrap();
        let rows = rows.iter().map(|row| format!("{row}\n"));
        fs::write(dir.path().join(name), rows.collect::<String>()).unwrap();
        let log = match harness {
            Harness::Grok => "events.jsonl",
            _ => name,
        };
        read_remarks(harness, &dir.path().join(log)).unwrap()
    }

    fn time(second: u32) -> String {
        format!("2026-12-24T01:00:{second:02}Z")
    }

    #[test]
    fn claude_code_keeps_what_was_said_before_a_summary() {
        let row = |id: u32, kind: &str, more: &Value| {
            let mut row = json!({"type": kind, "uuid": id.to_string(), "timestamp": time(id)});
            row.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            row
        };
        let says = |text: &str| json!({"message": {"content": text}});
        let reply = json!({"message": {"content": [
            {"type": "thinking", "thinking": "考え"},
            {"type": "text", "text": "直した password=hunter2"},
            {"type": "tool_use", "id": "t", "name": "Bash", "input": {}}]}});
        let result = json!({"message": {"content": [
            {"type": "tool_result", "tool_use_id": "t", "content": "結果"}]}});
        let queued = json!({"rendered": [], "attachment": {
            "type": "queued_command", "commandMode": "prompt", "prompt": "急いで"}});
        let mut side = row(5, "user", &says("サブエージェントへ"));
        side["isSidechain"] = json!(true);
        let mut summary = row(6, "user", &says("要約"));
        summary["isCompactSummary"] = json!(true);
        let mut meta = row(7, "user", &says("足された文"));
        meta["isMeta"] = json!(true);

        let remarks = read(
            Harness::ClaudeCode,
            "a.jsonl",
            &[
                row(
                    1,
                    "user",
                    &says("直して<system-reminder>覚えて</system-reminder>"),
                ),
                row(2, "assistant", &reply),
                row(3, "user", &result),
                row(4, "attachment", &queued),
                side,
                json!({"type": "system", "subtype": "compact_boundary", "uuid": "b"}),
                summary,
                meta,
                // 残した発言が、もう一度書かれた。
                row(1, "user", &says("直して")),
                row(8, "user", &says("続けて")),
            ],
        );
        assert_eq!(
            said(&remarks),
            [
                (Author::User, Some(AT + 1000), "直して"),
                (Author::Agent, Some(AT + 2000), "直した password=***"),
                (Author::User, Some(AT + 4000), "急いで"),
                (Author::User, Some(AT + 8000), "続けて"),
            ]
        );
    }

    #[test]
    fn codex_keeps_what_was_said_before_a_summary() {
        let row = |second: u32, kind: &str, payload: Value| json!({"type": kind, "timestamp": time(second), "payload": payload});
        let message = |role: &str, text: &str| {
            json!({"type": "message", "role": role,
                   "content": [{"type": "text", "text": text}]})
        };
        let remarks = read(
            Harness::Codex,
            "rollout-a.jsonl",
            &[
                row(0, "response_item", message("developer", "規則")),
                row(0, "response_item", message("user", "# AGENTS.md\n規約")),
                row(1, "response_item", message("user", "直して")),
                row(1, "event_msg", message("user", "直して")),
                row(2, "response_item", message("assistant", "直した")),
                row(3, "response_item", json!({"type": "reasoning"})),
                row(
                    4,
                    "compacted",
                    json!({"message": "要約", "replacement_history": [message("user", "直して")]}),
                ),
                row(5, "response_item", message("user", "続けて")),
            ],
        );
        assert_eq!(
            said(&remarks),
            [
                (Author::User, Some(AT + 1000), "直して"),
                (Author::Agent, Some(AT + 2000), "直した"),
                (Author::User, Some(AT + 5000), "続けて"),
            ]
        );
    }

    #[test]
    fn agy_keeps_what_was_said_before_a_summary() {
        let step = |second: u32, kind: &str, content: &str| {
            json!({"step_index": second, "type": kind, "status": "DONE",
                   "created_at": time(second), "content": content})
        };
        let remarks = read(
            Harness::Agy,
            "transcript.jsonl",
            &[
                step(
                    1,
                    "USER_INPUT",
                    "<USER_REQUEST>直して</USER_REQUEST><info>時刻</info>",
                ),
                step(2, "PLANNER_RESPONSE", "直した"),
                step(3, "PLANNER_RESPONSE", ""),
                step(4, "RUN_COMMAND", "結果"),
                step(5, "CHECKPOINT", "要約"),
                step(6, "USER_INPUT", "続けて"),
            ],
        );
        assert_eq!(
            said(&remarks),
            [
                (Author::User, Some(AT + 1000), "直して"),
                (Author::Agent, Some(AT + 2000), "直した"),
                (Author::User, Some(AT + 6000), "続けて"),
            ]
        );
    }

    #[test]
    fn replies_of_grok_are_put_together() {
        let update = |second: Millis, kind: &str, text: &str| {
            json!({"timestamp": AT / 1000 + second, "params": {
                "update": {"sessionUpdate": kind, "content": {"type": "text", "text": text}}}})
        };
        let remarks = read(
            Harness::Grok,
            "updates.jsonl",
            &[
                update(1, "user_message_chunk", "直して"),
                update(2, "agent_message_chunk", "調べ"),
                update(2, "agent_message_chunk", "ます。"),
                update(3, "tool_call", ""),
                update(4, "agent_message_chunk", "直した"),
                update(5, "user_message_chunk", "<system-reminder>結果"),
            ],
        );
        assert_eq!(
            said(&remarks),
            [
                (Author::User, Some(AT + 1000), "直して"),
                (Author::Agent, Some(AT + 2000), "調べます。"),
                (Author::Agent, Some(AT + 4000), "直した"),
            ]
        );
    }
}
