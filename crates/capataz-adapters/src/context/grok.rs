//! Grok Build の会話。
//!
//! `chat_history.jsonl` に、送る内容がそのままの順で残る。圧縮すると、残すものだけに書き直される。
//! 隔離した環境で Grok 0.2.3 を動かし、送られた通信と同じ並びになることを確かめた。

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use capataz_core::{Author, Context, ContextDraft, Harness, Millis, PartKind, estimate};
use serde::Deserialize;
use serde_json::Value;

use super::{Call, Calls, body, readable, tag, title_of};
use crate::discover::entries;
use crate::disk::open_log;
use crate::grok::{UPDATES, context_tokens, tool_detail};
use crate::lines::each_line;
use crate::log::parse_time;

const HISTORY: &str = "chat_history.jsonl";
const SIGNALS: &str = "signals.json";
/// 圧縮するたびに、圧縮した後の会話を1つずつ残すフォルダ
const CHECKPOINTS: &str = "compaction_checkpoints";

pub fn files(events: &Path) -> Vec<PathBuf> {
    let names = [HISTORY, UPDATES, SIGNALS, CHECKPOINTS];
    names.map(|name| events.with_file_name(name)).into()
}

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    content: Value,
    /// 利用者が書いたものでなければ、足した理由
    synthetic_reason: Option<String>,
    #[serde(default)]
    tool_calls: Vec<Asked>,
    #[serde(default)]
    tool_call_id: String,
    #[serde(default)]
    reasoning: Value,
}

#[derive(Deserialize)]
struct Asked {
    id: String,
    name: String,
    #[serde(default)]
    arguments: String,
}

#[derive(Deserialize)]
struct Checkpoint {
    created_at: String,
    compacted_history: Vec<Row>,
}

#[derive(Default, Deserialize)]
struct Signals {
    #[serde(rename = "contextWindowTokens")]
    limit: Option<u64>,
}

pub fn read(events: &Path) -> io::Result<Context> {
    let mut rows = Vec::new();
    let history = found(open_log(&events.with_file_name(HISTORY)))?;
    if let Some(history) = history {
        each_line(history, |line| {
            rows.extend(serde_json::from_slice::<Row>(line));
        })?;
    }
    let tokens = found(context_tokens(events.parent().unwrap_or(events)))?.flatten();
    let signals = std::fs::read(events.with_file_name(SIGNALS)).unwrap_or_default();
    let signals = serde_json::from_slice::<Signals>(&signals).unwrap_or_default();
    let summaries = summaries(&events.with_file_name(CHECKPOINTS));
    Ok(gather(&rows, &summaries, tokens, signals.limit))
}

/// 会話が始まったばかりのときは、まだファイルがない。
fn found<T>(file: io::Result<T>) -> io::Result<Option<T>> {
    match file {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        file => file.map(Some),
    }
}

/// これまでの要約と、圧縮した時刻。
fn summaries(checkpoints: &Path) -> BTreeMap<Millis, String> {
    let checkpoints = entries(checkpoints, false).filter_map(|(path, _)| {
        let checkpoint: Checkpoint = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let summary = checkpoint.compacted_history.iter().find_map(summary)?;
        Some((parse_time(&checkpoint.created_at)?, summary))
    });
    checkpoints.collect()
}

fn summary(row: &Row) -> Option<String> {
    let is_compaction = row.synthetic_reason.as_deref() == Some("compaction_meta");
    let (text, _) = body(&row.content);
    (is_compaction && tag(&text) != Some("user_info")).then_some(text)
}

fn gather(
    rows: &[Row],
    summaries: &BTreeMap<Millis, String>,
    tokens: Option<u64>,
    limit: Option<u64>,
) -> Context {
    let mut draft = ContextDraft::default();
    let current = rows.iter().rev().find_map(summary);
    let mut summarized_at = None;
    for (at, text) in summaries {
        if Some(text) == current.as_ref() {
            summarized_at = Some(*at);
        } else {
            draft.add(PartKind::PastSummaries, None, Some(*at), text);
        }
    }
    let mut calls = Calls::default();
    for row in rows {
        let (text, images) = body(&row.content);
        match row.kind.as_str() {
            "system" => draft.add(PartKind::System, None, None, &text),
            "assistant" => {
                let thinking = row.reasoning["text"].as_str().unwrap_or_default();
                draft.weigh(PartKind::Messages, estimate(thinking));
                if !text.trim().is_empty() {
                    draft.add_message(Author::Agent, None, None, &text);
                }
                for asked in &row.tool_calls {
                    calls.push(call(asked), None);
                }
            }
            "tool_result" => {
                draft.weigh(PartKind::Results, images);
                calls.answer(&row.tool_call_id, text);
            }
            "user" if summary(row).is_some() => {
                draft.add(PartKind::Summary, None, summarized_at, &text);
            }
            "user" => {
                draft.weigh(PartKind::Messages, images);
                said(row.synthetic_reason.as_deref(), &text, &mut draft);
            }
            _ => {}
        }
    }
    calls.put_in(&mut draft);
    draft.finish(Harness::Grok, tokens, limit)
}

fn call(asked: &Asked) -> Call {
    let input = serde_json::from_str::<Value>(&asked.arguments);
    let input = input.unwrap_or_else(|_| Value::String(asked.arguments.clone()));
    Call {
        id: asked.id.clone(),
        title: title_of(&asked.name, tool_detail(&input).as_deref()),
        input: readable(&input),
    }
}

/// 利用者の側から送った文。
fn said(reason: Option<&str>, text: &str, draft: &mut ContextDraft) {
    let query = text
        .split_once("<user_query>")
        .and_then(|(_, rest)| rest.rsplit_once("</user_query>"));
    if let Some((query, _)) = query {
        return draft.add_message(Author::User, None, None, query.trim());
    }
    let name = tag(text);
    // 処理の終わり際に割り込んだ指示にも、理由が付く。
    let reason = reason.filter(|reason| *reason != "interjection");
    let (kind, title) = match reason {
        Some("project_instructions") => (PartKind::Instructions, paths(text)),
        // 始めと圧縮の後では、見出しが違う。
        Some("system_reminder")
            if text.contains("skills are available") || text.contains("## Available Skills") =>
        {
            (PartKind::Skills, None)
        }
        Some(reason) => (PartKind::Added, name.or(Some(reason)).map(str::to_owned)),
        // サブエージェントの結果も、利用者の指示と同じ形で渡される。
        None if name.is_some() => (PartKind::Added, name.map(str::to_owned)),
        None => return draft.add_message(Author::User, None, None, text),
    };
    draft.add(kind, title, None, text);
}

/// `## From: ` に続けて書かれた、指示ファイルの場所。
fn paths(text: &str) -> Option<String> {
    let paths = text
        .lines()
        .filter_map(|line| line.strip_prefix("## From: "));
    let paths = paths.collect::<Vec<_>>().join(", ");
    (!paths.is_empty()).then_some(paths)
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use serde_json::json;
    use std::fs;

    fn user(reason: Option<&str>, text: &str) -> Value {
        let content = json!([{"type": "text", "text": text}]);
        json!({"type": "user", "content": content, "synthetic_reason": reason})
    }

    const RULES: &str = "<system-reminder>\n## From: /w/AGENTS.md\n規約\n</system-reminder>";
    const PLACE: &str = "<user_info>\n/w\n</user_info>";

    fn write(folder: &Path, name: &str, rows: &[Value]) {
        let lines: String = rows.iter().map(|row| format!("{row}\n")).collect();
        fs::write(folder.join(name), lines).unwrap();
    }

    #[test]
    fn what_was_sent_is_sorted_by_kind() {
        let dir = tempfile::tempdir().unwrap();
        let events = dir.path().join("events.jsonl");
        assert_eq!(read(&events).unwrap().tokens, None, "まだ何もない");

        let skills = "<system-reminder>\nThe following skills are available for use:";
        let calls =
            json!([{"id": "c", "name": "read_file", "arguments": r#"{"target_file":"a"}"#}]);
        let rows = [
            json!({"type": "system", "content": "役割"}),
            user(None, PLACE),
            user(Some("project_instructions"), RULES),
            user(Some("system_reminder"), skills),
            user(None, "<user_query>\n直して\n</user_query>"),
            json!({"type": "assistant", "content": "", "tool_calls": calls,
                   "reasoning": {"text": "考える"}}),
            json!({"type": "tool_result", "tool_call_id": "c", "content": "全文"}),
            user(Some("task_completed"), "終わった"),
            user(Some("interjection"), "急いで"),
            json!({"type": "assistant", "content": "直しました。"}),
        ];
        write(dir.path(), HISTORY, &rows);
        let update = json!({"timestamp": 1, "params": {"update": {"sessionUpdate": "agent_message_chunk"},
                            "_meta": {"totalTokens": 700}}});
        write(dir.path(), UPDATES, &[update]);
        write(
            dir.path(),
            SIGNALS,
            &[json!({"contextWindowTokens": 128_000})],
        );
        let context = read(&events).unwrap();
        assert_eq!((context.tokens, context.limit), (Some(700), Some(128_000)));
        assert_eq!(
            shown(&context),
            [
                (PartKind::System, "", "役割"),
                (PartKind::Instructions, "/w/AGENTS.md", RULES),
                (PartKind::Skills, "", skills),
                (PartKind::Messages, "", "直して"),
                (PartKind::Messages, "", "急いで"),
                (PartKind::Messages, "", "直しました。"),
                (PartKind::Results, "read_file: a", "target_file: a\n\n全文"),
                (PartKind::Added, "user_info", PLACE),
                (PartKind::Added, "task_completed", "終わった"),
            ]
        );
    }

    #[test]
    fn earlier_summaries_are_kept_apart() {
        let dir = tempfile::tempdir().unwrap();
        let compacted = |summary: &str| {
            json!([
                user(Some("compaction_meta"), PLACE),
                user(Some("compaction_meta"), summary),
                user(Some("system_reminder"), "## Available Skills"),
            ])
        };
        let folder = dir.path().join(CHECKPOINTS);
        fs::create_dir(&folder).unwrap();
        // ファイルの名前は、作った順にならない。
        for (name, second, summary) in [("b.json", 1, "1回目"), ("a.json", 2, "2回目")] {
            let row = json!({"created_at": format!("2026-12-24T01:00:0{second}Z"),
                             "compacted_history": compacted(summary)});
            write(&folder, name, &[row]);
        }
        write(dir.path(), HISTORY, compacted("2回目").as_array().unwrap());
        let row = |update: Value, meta: Value| json!({"timestamp": 1, "params": {"update": update, "_meta": meta}});
        let updates = [
            row(
                json!({"sessionUpdate": "agent_message_chunk"}),
                json!({"totalTokens": 90_000}),
            ),
            row(
                json!({"sessionUpdate": "auto_compact_completed", "tokens_after": 5000}),
                json!({}),
            ),
        ];
        write(dir.path(), UPDATES, &updates);
        let context = read(&dir.path().join("events.jsonl")).unwrap();
        assert_eq!(context.tokens, Some(5000));
        assert_eq!(
            shown(&context),
            [
                (PartKind::Summary, "", "2回目"),
                (PartKind::Skills, "", "## Available Skills"),
                (PartKind::Added, "user_info", PLACE),
                (PartKind::PastSummaries, "", "1回目"),
            ]
        );
        let summary = context
            .parts
            .iter()
            .find(|one| one.kind == PartKind::Summary);
        assert!(summary.unwrap().entries[0].at.is_some());
    }
}
