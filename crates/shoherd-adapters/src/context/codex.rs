//! Codex の会話ログ。
//!
//! 送った内容は `response_item` の行に、送った順に残る。圧縮すると `compacted` の行ができ、そこにある
//! `replacement_history` に置き換わる。要約は、読める文のことも、暗号化されていることもある。
//! 圧縮の行は手元に実例がなく、公開されているソースに合わせている。ソースでは、残した指示の最後の
//! 1つの前に始めの指示を入れ直し、要約を最後に置く。

use std::io::{self, BufRead};

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;
use shoherd_core::{
    Author, Context, ContextDraft, Harness, IMAGE_TOKENS, Millis, PartKind, Remark,
};

use super::{Call, Calls, Said, body, tag, title_of};
use crate::codex::tool_call;
use crate::lines::each_line;
use crate::log::parse_time;

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    #[serde(borrow)]
    payload: Option<&'a RawValue>,
}

/// 暗号化された文は、もとの文の倍ほどの長さになる。
const SEALED_CHARS_PER_TOKEN: u64 = 6;

#[derive(Default)]
struct Reading {
    base: Option<String>,
    items: Vec<(Option<Millis>, Value)>,
    /// 直近の圧縮の要約と、その前のもの
    summary: Option<(Option<Millis>, String)>,
    past: Vec<(Option<Millis>, String)>,
    tokens: Option<u64>,
    limit: Option<u64>,
}

pub fn read(log: impl BufRead) -> io::Result<Context> {
    let mut reading = Reading::default();
    each_line(log, |line| {
        if let Ok(Line {
            kind,
            timestamp,
            payload: Some(payload),
        }) = serde_json::from_slice::<Line>(line)
        {
            let at = timestamp.as_deref().and_then(parse_time);
            reading.push(&kind, at, payload.get());
        }
    })?;
    Ok(reading.finish())
}

/// 会話のすべての発言。圧縮して送られなくなったものと、やり直して捨てたものも含む。
pub fn remarks(log: impl BufRead) -> io::Result<Vec<Remark>> {
    let mut found = Vec::new();
    each_line(log, |line| {
        if let Ok(Line {
            kind,
            timestamp,
            payload: Some(payload),
        }) = serde_json::from_slice::<Line>(line)
            && kind == "response_item"
            && payload.get().contains("\"message\"")
            && let Ok(item) = serde_json::from_str::<Value>(payload.get())
            && item["type"] == "message"
        {
            let at = timestamp.as_deref().and_then(parse_time);
            if item["role"] == "assistant" {
                let texts = texts(&item);
                found.extend(texts.map(|(text, _)| Remark::new(Author::Agent, at, text)));
            } else {
                let own = said(&item).filter(|one| one.is_own);
                found.extend(own.map(|one| Remark::new(Author::User, at, &one.text)));
            }
        }
    })?;
    Ok(found)
}

impl Reading {
    fn push(&mut self, kind: &str, at: Option<Millis>, payload: &str) {
        // 表示用の控え（`item_completed`）は、結果の本文を含んで大きい。
        let is_used = match kind {
            "session_meta" => self.base.is_none(),
            "event_msg" => {
                payload.contains("\"token_count\"") || payload.contains("\"thread_rolled_back\"")
            }
            "response_item" | "compacted" => true,
            _ => false,
        };
        if !is_used {
            return;
        }
        let Ok(mut payload) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        match kind {
            "session_meta" => {
                let base = payload["base_instructions"]["text"].as_str();
                self.base = base.map(str::to_owned);
            }
            "response_item" => self.items.push((at, payload)),
            "compacted" => self.compact(at, &mut payload),
            _ => self.event(&payload),
        }
    }

    fn event(&mut self, event: &Value) {
        match event["type"].as_str() {
            Some("token_count") => {
                let info = &event["info"];
                self.tokens = info["last_token_usage"]["total_tokens"]
                    .as_u64()
                    .or(self.tokens);
                self.limit = info["model_context_window"].as_u64().or(self.limit);
            }
            // 指示をやり直すと、その指示から後ろがなくなる。
            Some("thread_rolled_back") => {
                for _ in 0..event["num_turns"].as_u64().unwrap_or_default() {
                    let Some(at) = self.items.iter().rposition(|(_, item)| is_prompt(item)) else {
                        break;
                    };
                    self.items.truncate(at);
                }
            }
            _ => {}
        }
    }

    fn compact(&mut self, at: Option<Millis>, payload: &mut Value) {
        self.past.extend(self.summary.take());
        let message = payload["message"].as_str().unwrap_or_default();
        if !message.is_empty() {
            self.summary = Some((at, message.to_owned()));
        }
        match payload["replacement_history"].take() {
            Value::Array(items) => {
                self.items = items.into_iter().map(|item| (at, item)).collect();
            }
            // 前の形の記録には、置き換わった内容がない。始めの指示だけが残る。
            _ => self.items.retain(|(_, item)| is_instruction(item)),
        }
        // 次の応答まで、圧縮した後の量は分からない。
        self.tokens = None;
    }

    fn finish(self) -> Context {
        let mut draft = ContextDraft::default();
        for (at, text) in &self.past {
            draft.add(PartKind::PastSummaries, None, *at, text);
        }
        if let Some(base) = &self.base {
            draft.add(PartKind::System, None, None, base);
        }
        if let Some((at, text)) = &self.summary {
            draft.add(PartKind::Summary, None, *at, text);
        }
        let mut calls = Calls::default();
        for (at, item) in &self.items {
            match item["type"].as_str().unwrap_or_default() {
                "message" => self.message(item, *at, &mut draft),
                "additional_tools" => tools(item, &mut draft),
                "reasoning" => draft.weigh(PartKind::Remarks, sealed(item)),
                "compaction" | "compaction_summary" => {
                    draft.add_unreadable(PartKind::Summary, *at, sealed(item));
                }
                kind if kind.ends_with("_output") => {
                    let (text, images) = body(&item["output"]);
                    draft.weigh(PartKind::Results, images);
                    calls.answer(item["call_id"].as_str().unwrap_or_default(), text);
                }
                kind if kind.ends_with("_call") => {
                    if let Some(call) = call(item) {
                        calls.push(call, *at);
                    }
                }
                _ => {}
            }
        }
        calls.put_in(&mut draft);
        draft.finish(Harness::Codex, self.tokens, self.limit)
    }

    fn message(&self, item: &Value, at: Option<Millis>, draft: &mut ContextDraft) {
        let role = item["role"].as_str().unwrap_or_default();
        for (text, kind) in texts(item) {
            let is_known = |known: Option<&str>| known == Some(text);
            if is_known(self.base.as_deref())
                || is_known(self.summary.as_ref().map(|(_, text)| text.as_str()))
            {
                continue;
            }
            let part = match role {
                "developer" | "system" => developer_part(kind),
                "user" if is_agents_md(text, kind) => PartKind::Instructions,
                "user" if is_added(text, kind) => PartKind::Added,
                _ => {
                    let is_agent = role == "assistant";
                    let author = if is_agent {
                        Author::Agent
                    } else {
                        Author::User
                    };
                    draft.add_remark(author, None, at, text);
                    continue;
                }
            };
            draft.add(part, title(text, kind).map(str::to_owned), at, text);
        }
        let images = item["content"].as_array().into_iter().flatten();
        let images = images.filter(|part| part["type"] == "input_image").count();
        draft.weigh(PartKind::Remarks, images as u64 * IMAGE_TOKENS);
    }
}

/// 応答でない文を、利用者の発言と、足された文に分ける。
pub fn said(item: &Value) -> impl Iterator<Item = Said> {
    let is_user = item["role"] == "user";
    texts(item).map(move |(text, kind)| {
        if is_user && !is_agents_md(text, kind) && !is_added(text, kind) {
            Said::own(text)
        } else {
            Said::added(title(text, kind), text)
        }
    })
}

fn title<'a>(text: &'a str, kind: Option<&'a str>) -> Option<&'a str> {
    kind.filter(|kind| *kind != "unknown").or_else(|| tag(text))
}

/// 部品ごとの文と、`skills.instructions` のような種類。
fn texts(item: &Value) -> impl Iterator<Item = (&str, Option<&str>)> {
    let kinds = &item["internal_chat_message_metadata_passthrough"]["content_item_kinds"];
    let parts = item["content"].as_array().into_iter().flatten().enumerate();
    parts.filter_map(|(at, part)| Some((part["text"].as_str()?, kinds[at].as_str())))
}

/// 始めに渡す指示か、途中で状態を伝えるために足したものか。
fn developer_part(kind: Option<&str>) -> PartKind {
    let kind = kind.unwrap_or_default();
    let is_news = kind.starts_with("exec.")
        || ["_aborted", ".incremental_update", "_change"]
            .iter()
            .any(|end| kind.ends_with(end));
    match kind {
        "model.base_instructions" => PartKind::System,
        _ if is_news => PartKind::Added,
        _ => PartKind::Skills,
    }
}

fn is_agents_md(text: &str, kind: Option<&str>) -> bool {
    kind.is_some_and(|kind| kind.starts_with("agents_md")) || text.starts_with("# AGENTS.md")
}

fn is_added(text: &str, kind: Option<&str>) -> bool {
    match kind {
        None | Some("unknown") => tag(text).is_some(),
        Some(kind) => !kind.starts_with("user."),
    }
}

/// 利用者の指示か。
fn is_prompt(item: &Value) -> bool {
    let is_own = |(text, kind)| !is_agents_md(text, kind) && !is_added(text, kind);
    item["type"] == "message" && item["role"] == "user" && texts(item).any(is_own)
}

fn is_instruction(item: &Value) -> bool {
    match item["type"].as_str() {
        Some("additional_tools") => true,
        Some("message") => item["role"] != "assistant" && !is_prompt(item),
        _ => false,
    }
}

fn sealed(item: &Value) -> u64 {
    let length = item["encrypted_content"].as_str().map_or(0, str::len);
    length as u64 / SEALED_CHARS_PER_TOKEN
}

fn tools(item: &Value, draft: &mut ContextDraft) {
    for tool in item["tools"].as_array().into_iter().flatten() {
        let name = tool["name"]
            .as_str()
            .or(tool["type"].as_str())
            .map(str::to_owned);
        let text = serde_json::to_string_pretty(tool).unwrap_or_default();
        draft.add(PartKind::Tools, name, None, &text);
    }
}

pub fn call(item: &Value) -> Option<Call> {
    let input = item["arguments"]
        .as_str()
        .or(item["input"].as_str())
        .unwrap_or_default();
    let shown = tool_call(item["name"].as_str().unwrap_or("Shell").to_owned(), input);
    Some(Call {
        id: item["call_id"].as_str()?.to_owned(),
        title: title_of(&shown.name, shown.detail.as_deref()),
        input: input.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{leaves, shown};
    use super::*;
    use serde_json::json;

    fn log(rows: &[(&str, Value)]) -> Context {
        let lines = rows.iter().map(|(kind, payload)| {
            let time = "2026-12-24T01:00:00.000Z";
            format!(
                "{}\n",
                json!({"type": kind, "timestamp": time, "payload": payload})
            )
        });
        read(lines.collect::<String>().as_bytes()).unwrap()
    }

    fn message(role: &str, parts: &[(&str, &str)]) -> (&'static str, Value) {
        let content: Vec<_> = parts
            .iter()
            .map(|(_, text)| json!({"type": "input_text", "text": text}))
            .collect();
        let kinds: Vec<_> = parts.iter().map(|(kind, _)| *kind).collect();
        let item = json!({"type": "message", "role": role, "content": content,
            "internal_chat_message_metadata_passthrough": {"content_item_kinds": kinds}});
        ("response_item", item)
    }

    fn start() -> Vec<(&'static str, Value)> {
        let tools =
            json!({"type": "additional_tools", "tools": [{"type": "namespace", "name": "web"}]});
        vec![
            (
                "session_meta",
                json!({"base_instructions": {"text": "基本"}}),
            ),
            ("response_item", tools),
            message("developer", &[("model.base_instructions", "基本")]),
            message(
                "developer",
                &[
                    ("host_skills.instructions", "スキル"),
                    ("unknown", "<tools>\nツール"),
                ],
            ),
            message(
                "user",
                &[
                    ("agents_md.instructions", "# AGENTS.md\n規約"),
                    ("environments.environment_context", "<environment_context>"),
                ],
            ),
            message("user", &[("user.text", "直して")]),
            (
                "response_item",
                json!({"type": "function_call", "call_id": "a", "name": "shell",
                "arguments": r#"{"cmd":"ls"}"#}),
            ),
            (
                "response_item",
                json!({"type": "function_call_output", "call_id": "a", "output": "a.rs"}),
            ),
            (
                "event_msg",
                json!({"type": "token_count", "info": {
                "last_token_usage": {"total_tokens": 900}, "model_context_window": 4000}}),
            ),
        ]
    }

    const INSTRUCTIONS: [(PartKind, &str, &str); 5] = [
        (PartKind::System, "", "基本"),
        (PartKind::Skills, "host_skills.instructions", "スキル"),
        (PartKind::Skills, "tools", "<tools>\nツール"),
        (
            PartKind::Instructions,
            "agents_md.instructions",
            "# AGENTS.md\n規約",
        ),
        (
            PartKind::Added,
            "environments.environment_context",
            "<environment_context>",
        ),
    ];

    #[test]
    fn what_is_sent_is_sorted_by_kind_without_repeating_the_base() {
        let context = log(&start());
        assert_eq!((context.tokens, context.limit), (Some(900), Some(4000)));
        let mut expected = INSTRUCTIONS.to_vec();
        let results = (PartKind::Results, "shell: ls", "{\"cmd\":\"ls\"}\n\na.rs");
        let added = expected.len() - 1;
        expected.splice(added..added, [(PartKind::Remarks, "", "直して"), results]);
        assert_eq!(shown(&context), expected);
        let count = |kind| {
            leaves(&context)
                .find(|part| part.kind == kind)
                .unwrap()
                .count
        };
        assert_eq!((count(PartKind::Tools), count(PartKind::Remarks)), (1, 1));
    }

    #[test]
    fn a_compaction_replaces_the_history() {
        let mut rows = start();
        rows.push(("compacted", json!({"message": "1回目"})));
        let context = log(&rows);
        let mut expected = INSTRUCTIONS.to_vec();
        expected.insert(expected.len() - 1, (PartKind::Summary, "", "1回目"));
        assert_eq!(shown(&context), expected);
        assert_eq!(context.tokens, None);

        let sealed = json!({"type": "compaction", "encrypted_content": "x".repeat(600)});
        let (_, kept) = message("developer", &[("host_skills.instructions", "新しいスキル")]);
        rows.push((
            "compacted",
            json!({"message": "", "replacement_history": [kept, sealed]}),
        ));
        assert_eq!(
            shown(&log(&rows)),
            [
                (PartKind::System, "", "基本"),
                (PartKind::Skills, "host_skills.instructions", "新しいスキル"),
                (PartKind::Summary, "", "読めない"),
                (PartKind::PastSummaries, "", "1回目"),
            ]
        );
    }

    #[test]
    fn a_rolled_back_turn_is_gone() {
        let mut rows = start();
        rows.push((
            "event_msg",
            json!({"type": "thread_rolled_back", "num_turns": 1}),
        ));
        assert_eq!(shown(&log(&rows)), INSTRUCTIONS);
    }
}
