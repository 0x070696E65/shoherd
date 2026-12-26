//! Claude Code の会話ログ。行を選ぶ規則は specs/Context.tla
//!
//! 圧縮すると `compact_boundary` の行ができ、続きに必要な文はその後に書き直される。足された文には、
//! 送ったときの形（`rendered`）が付く。付いていないものは送られていない。

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead};

use capataz_core::{Author, Context, ContextDraft, IMAGE_TOKENS, Millis, PartKind, estimate};
use memchr::memmem;
use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use super::{Call, body, readable, tag, title_of};
use crate::claude::{Usage, tool_detail};
use crate::lines::each_line;
use crate::log::parse_time;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    uuid: Option<String>,
    parent_uuid: Option<String>,
    timestamp: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_compact_summary: bool,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
    #[serde(borrow)]
    attachment: Option<&'a RawValue>,
    rendered: Option<Value>,
    compact_metadata: Option<Compaction>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compaction {
    preserved_messages: Option<Preserved>,
}

#[derive(Deserialize)]
struct Preserved {
    uuids: HashSet<String>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    usage: Option<Usage>,
    #[serde(default)]
    content: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attachment {
    #[serde(rename = "type")]
    kind: String,
    command_mode: Option<String>,
    /// 処理中に送った指示の、足された文を除いたもの
    #[serde(default)]
    prompt: Value,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    files: Vec<InstructionFile>,
    #[serde(default)]
    system_prompt: Vec<String>,
    #[serde(default)]
    tools: Vec<Tool>,
}

#[derive(Deserialize)]
struct InstructionFile {
    path: Option<String>,
}

#[derive(Deserialize)]
struct Tool {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    schema: Value,
}

struct Row {
    id: String,
    parent: Option<String>,
    at: Option<Millis>,
    /// 圧縮のときに、そのまま残された
    is_preserved: bool,
    body: Body,
}

enum Body {
    Summary(String),
    Reply(Message),
    User {
        is_meta: bool,
        content: Value,
    },
    Note {
        attachment: Attachment,
        text: String,
    },
    Prompt(Attachment),
    /// 枝をつなぐだけの行
    Link,
}

pub fn read(log: impl BufRead) -> io::Result<Context> {
    let mut rows: Vec<Row> = Vec::new();
    let mut draft = ContextDraft::default();
    each_line(log, |line| {
        // 送った内容の控えなど、会話の行でない大きな行を読まずに飛ばす。
        if memmem::find(line, b"\"uuid\"").is_none() {
            return;
        }
        let Ok(mut line) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        if line.is_sidechain {
            return;
        }
        if line.subtype.as_deref() == Some("compact_boundary") {
            compact(&mut rows, &mut draft, line.compact_metadata.take());
        }
        rows.extend(row(line));
    })?;
    Ok(gather(&rows, draft))
}

/// 要約を過去のものとし、残された行だけにする。
fn compact(rows: &mut Vec<Row>, draft: &mut ContextDraft, compaction: Option<Compaction>) {
    for row in rows.iter() {
        if let Body::Summary(text) = &row.body {
            draft.add(PartKind::PastSummaries, None, row.at, text);
        }
    }
    let kept = compaction.and_then(|one| one.preserved_messages);
    let kept = kept.map(|one| one.uuids).unwrap_or_default();
    rows.retain(|row| kept.contains(&row.id));
    for row in rows {
        row.is_preserved = true;
    }
}

fn row(line: Line) -> Option<Row> {
    let parse = |raw: &RawValue| serde_json::from_str::<Message>(raw.get()).ok();
    let message = line.message.and_then(parse);
    let attachment =
        (line.attachment).and_then(|raw| serde_json::from_str::<Attachment>(raw.get()).ok());
    let body = match (line.kind.as_str(), message, attachment) {
        ("user", Some(message), _) if line.is_compact_summary => {
            Body::Summary(body(&message.content).0)
        }
        ("user", Some(message), _) => Body::User {
            is_meta: line.is_meta,
            content: message.content,
        },
        ("assistant", Some(message), _) => Body::Reply(message),
        ("attachment", _, Some(attachment)) => match line.rendered {
            Some(rendered) => Body::Note {
                text: rendered_text(&rendered),
                attachment,
            },
            None if attachment.kind == "prompt_snapshot" => Body::Prompt(attachment),
            None => Body::Link,
        },
        _ => Body::Link,
    };
    Some(Row {
        id: line.uuid?,
        parent: line.parent_uuid,
        at: line.timestamp.as_deref().and_then(parse_time),
        is_preserved: false,
        body,
    })
}

fn rendered_text(rendered: &Value) -> String {
    let parts = rendered.as_array().into_iter().flatten();
    let texts = parts.map(|part| body(&part["content"]).0);
    texts.collect::<Vec<_>>().join("\n")
}

/// 送られている行か。
fn chosen(rows: &[Row]) -> Vec<bool> {
    let index: HashMap<&str, usize> = (rows.iter().enumerate())
        .map(|(at, row)| (row.id.as_str(), at))
        .collect();
    let parent = |row: &Row| index.get(row.parent.as_deref()?).copied();
    let mut chosen: Vec<bool> = rows.iter().map(|row| row.is_preserved).collect();

    // 最後の発言から親をたどる。やり直して捨てた枝は、ここに入らない。
    let is_note = |row: &Row| matches!(row.body, Body::Note { .. } | Body::Prompt(_) | Body::Link);
    let last = rows.iter().rposition(|row| !is_note(row));
    let mut next = last.or(rows.len().checked_sub(1));
    let mut seen = HashSet::new();
    while let Some(at) = next.filter(|at| seen.insert(*at)) {
        chosen[at] = true;
        next = parent(&rows[at]);
    }

    // ツールを同時に呼んだ返答は、同じ ID の行に分かれる。枝は、そのうちの1つしか通らない。
    let replies: HashSet<_> = rows_of(rows, &chosen)
        .filter_map(|row| reply_id(row))
        .collect();
    for (at, row) in rows.iter().enumerate() {
        chosen[at] |= reply_id(row).is_some_and(|id| replies.contains(id));
    }
    let calls: HashSet<_> = rows_of(rows, &chosen).flat_map(call_ids).collect();
    for (at, row) in rows.iter().enumerate() {
        chosen[at] |= result_ids(row).any(|id| calls.contains(id));
    }
    // 付いた文は、付いた先より後に書かれる。
    for (at, row) in rows.iter().enumerate() {
        chosen[at] |= is_note(row) && parent(row).is_some_and(|at| chosen[at]);
    }
    chosen
}

fn rows_of<'a>(rows: &'a [Row], chosen: &[bool]) -> impl Iterator<Item = &'a Row> {
    rows.iter()
        .zip(chosen)
        .filter(|(_, is_chosen)| **is_chosen)
        .map(|(row, _)| row)
}

fn reply_id(row: &Row) -> Option<&str> {
    match &row.body {
        Body::Reply(message) => message.id.as_deref(),
        _ => None,
    }
}

fn blocks(row: &Row) -> impl Iterator<Item = &Value> {
    let content = match &row.body {
        Body::Reply(message) => message.content.as_array(),
        Body::User { content, .. } => content.as_array(),
        _ => None,
    };
    content.into_iter().flatten()
}

fn call_ids(row: &Row) -> impl Iterator<Item = &str> {
    let calls = blocks(row).filter(|block| block["type"] == "tool_use");
    calls.filter_map(|block| block["id"].as_str())
}

fn result_ids(row: &Row) -> impl Iterator<Item = &str> {
    blocks(row).filter_map(|block| block["tool_use_id"].as_str())
}

fn gather(rows: &[Row], mut draft: ContextDraft) -> Context {
    let is_chosen = chosen(rows);
    let mut tokens = None;
    let mut calls: Vec<(Call, Option<Millis>)> = Vec::new();
    let mut results = HashMap::new();
    let mut prompt = None;
    for row in rows_of(rows, &is_chosen) {
        match &row.body {
            Body::Summary(text) => draft.add(PartKind::Summary, None, row.at, text),
            Body::Reply(message) => {
                // 応答がなかったときの行では、量が 0 になる。
                let used = message.usage.as_ref().map(Usage::context);
                tokens = used.filter(|used| *used > 0).or(tokens);
                calls.extend(reply(message, row.at, &mut draft).map(|call| (call, row.at)));
            }
            Body::User { is_meta, content } => {
                for (text, is_text) in user(content, &mut draft, &mut results) {
                    said(&text, *is_meta || !is_text, row.at, &mut draft);
                }
            }
            Body::Note { attachment, text } => note(attachment, text, row.at, &mut draft),
            Body::Prompt(attachment) => prompt = Some(attachment),
            Body::Link => {}
        }
    }
    if let Some(attachment) = prompt {
        let text = attachment.system_prompt.join("\n\n");
        draft.add(PartKind::System, None, None, &text);
        for tool in &attachment.tools {
            let schema = serde_json::to_string_pretty(&tool.schema).unwrap_or_default();
            let text = format!("{}\n\n{schema}", tool.description);
            draft.add(PartKind::Tools, Some(tool.name.clone()), None, &text);
        }
    }
    for (call, at) in calls {
        let result = results.remove(&call.id).unwrap_or_default();
        let text = format!("{}\n\n{result}", call.input);
        draft.add(PartKind::Results, Some(call.title), at, text.trim_end());
    }
    draft.finish(tokens, None)
}

/// 返答の文を加え、ツールの呼び出しを返す。
fn reply<'a>(
    message: &'a Message,
    at: Option<Millis>,
    draft: &mut ContextDraft,
) -> impl Iterator<Item = Call> + use<'a> {
    let blocks = message
        .content
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for block in blocks {
        match block["type"].as_str() {
            Some("text") => {
                let text = block["text"].as_str().unwrap_or_default();
                draft.add_message(Author::Agent, None, at, text);
            }
            Some("thinking") => {
                let text = block["thinking"].as_str().unwrap_or_default();
                draft.weigh(PartKind::Messages, estimate(text));
            }
            _ => {}
        }
    }
    blocks
        .iter()
        .filter(|block| block["type"] == "tool_use")
        .filter_map(|block| {
            let name = block["name"].as_str()?;
            Some(Call {
                id: block["id"].as_str()?.to_owned(),
                title: title_of(name, tool_detail(&block["input"], None).as_deref()),
                input: readable(&block["input"]),
            })
        })
}

/// ツールの結果を分け、残りの文を返す。
fn user(
    content: &Value,
    draft: &mut ContextDraft,
    results: &mut HashMap<String, String>,
) -> Vec<(String, bool)> {
    let Value::Array(blocks) = content else {
        return vec![(content.as_str().unwrap_or_default().to_owned(), true)];
    };
    let mut texts = Vec::new();
    for block in blocks {
        if let Some(id) = block["tool_use_id"].as_str() {
            let (text, images) = body(&block["content"]);
            draft.weigh(PartKind::Results, images);
            results.insert(id.to_owned(), text);
        } else if let Some(text) = block["text"].as_str() {
            texts.push((text.to_owned(), true));
        } else {
            draft.weigh(PartKind::Messages, IMAGE_TOKENS);
        }
    }
    texts
}

const REMINDER: (&str, &str) = ("<system-reminder>", "</system-reminder>");

/// 利用者の発言と、そこに足された文を分ける。
fn said(text: &str, is_added: bool, at: Option<Millis>, draft: &mut ContextDraft) {
    let mut own = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(REMINDER.0) {
        let (reminder, after) = after.split_once(REMINDER.1).unwrap_or((after, ""));
        own.push_str(before);
        let title = Some("system-reminder".to_owned());
        draft.add(PartKind::Added, title, at, reminder.trim());
        rest = after;
    }
    own.push_str(rest);
    let own = own.trim();
    let name = tag(own).filter(|name| {
        *name == "task-notification"
            || ["command-", "local-command-", "bash-"]
                .iter()
                .any(|start| name.starts_with(start))
    });
    if own.is_empty() {
    } else if is_added || name.is_some() {
        draft.add(PartKind::Added, name.map(str::to_owned), at, own);
    } else {
        draft.add_message(Author::User, None, at, own);
    }
}

fn note(attachment: &Attachment, text: &str, at: Option<Millis>, draft: &mut ContextDraft) {
    let kind = attachment.kind.as_str();
    let paths: Vec<_> = attachment
        .files
        .iter()
        .filter_map(|file| file.path.as_deref())
        .collect();
    let part = match kind {
        "instructions" | "nested_memory" => PartKind::Instructions,
        "skill_listing"
        | "agent_listing_delta"
        | "mcp_instructions_delta"
        | "deferred_tools_delta"
        | "invoked_skills" => PartKind::Skills,
        // 処理中に送った指示も、ここに記録される。ほかのエージェントからのものは、利用者の発言にしない。
        "queued_command"
            if attachment.command_mode.as_deref() == Some("prompt") && !attachment.is_meta =>
        {
            let (prompt, _) = body(&attachment.prompt);
            let title = prompt.lines().find(|line| !line.trim().is_empty());
            draft.add_message(Author::User, title.map(str::to_owned), at, text);
            return;
        }
        _ => PartKind::Added,
    };
    let title = if paths.is_empty() {
        kind.to_owned()
    } else {
        paths.join(", ")
    };
    draft.add(part, Some(title), at, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use capataz_core::ContextPart;
    use serde_json::json;

    /// 行の番号を ID と時刻に使う。
    fn log(rows: &[(u32, u32, Value)]) -> Context {
        let lines = rows.iter().map(|(id, parent, row)| {
            let mut row = row.clone();
            row["uuid"] = json!(id.to_string());
            row["parentUuid"] = if *parent == 0 {
                Value::Null
            } else {
                json!(parent.to_string())
            };
            row["timestamp"] = json!(format!("2026-12-24T01:00:{id:02}.000Z"));
            format!("{row}\n")
        });
        read(lines.collect::<String>().as_bytes()).unwrap()
    }

    fn prompt(text: &str) -> Value {
        json!({"type": "user", "message": {"role": "user", "content": text}})
    }

    fn call(reply: &str, id: &str, used: u64) -> Value {
        json!({"type": "assistant", "message": {"id": reply, "usage": {"input_tokens": used},
            "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": id}}]}})
    }

    fn result(id: &str, text: &str) -> Value {
        json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "content": text}]}})
    }

    fn note(kind: &str, text: &str) -> Value {
        json!({"type": "attachment", "attachment": {"type": kind}, "rendered": [{"content": text}]})
    }

    fn boundary(kept: &[&str]) -> Value {
        json!({"type": "system", "subtype": "compact_boundary",
            "compactMetadata": {"preservedMessages": {"uuids": kept}}})
    }

    fn summary(text: &str) -> Value {
        let mut row = prompt(text);
        row["isCompactSummary"] = json!(true);
        row
    }

    fn part(context: &Context, kind: PartKind) -> &ContextPart {
        context.parts.iter().find(|part| part.kind == kind).unwrap()
    }

    fn shown(context: &Context, kind: PartKind) -> Vec<(&str, &str)> {
        let found = context.parts.iter().filter(|part| part.kind == kind);
        found
            .flat_map(|part| &part.entries)
            .map(|entry| {
                let title = entry.title.as_deref().unwrap_or_default();
                (title, entry.text.as_deref().unwrap_or_default())
            })
            .collect()
    }

    // specs/Context.tla の FindsWhatIsSent
    #[test]
    fn tools_called_together_are_found_and_the_abandoned_branch_is_not() {
        let context = log(&[
            (1, 0, prompt("やめた指示")),
            (2, 1, call("m0", "old", 10)),
            (3, 2, result("old", "捨てた結果")),
            (4, 0, prompt("直して")),
            (5, 4, call("m1", "a", 100)),
            (6, 5, call("m1", "b", 100)),
            (7, 6, result("b", "B の結果")),
            (8, 5, result("a", "A の結果")),
            (9, 8, note("date", "今日")),
            (10, 7, note("critical_system_reminder", "注意")),
        ]);
        assert_eq!(context.tokens, Some(100));
        assert_eq!(
            shown(&context, PartKind::Results),
            [
                ("Bash: a", "command: a\n\nA の結果"),
                ("Bash: b", "command: b\n\nB の結果")
            ]
        );
        assert_eq!(
            shown(&context, PartKind::Added),
            [("date", "今日"), ("critical_system_reminder", "注意")]
        );
        assert_eq!(part(&context, PartKind::Messages).count, 1);
    }

    #[test]
    fn a_compaction_leaves_the_summary_and_the_preserved_messages() {
        let context = log(&[
            (1, 0, prompt("始めて")),
            (2, 1, call("m1", "a", 100)),
            (3, 2, result("a", "消える結果")),
            (4, 0, boundary(&[])),
            (5, 4, summary("1回目")),
            (6, 5, call("m2", "b", 200)),
            (7, 6, result("b", "残る結果")),
            (8, 0, boundary(&["6", "7"])),
            (9, 8, note("skill_listing", "スキル")),
            (10, 9, summary("2回目")),
        ]);
        assert_eq!(shown(&context, PartKind::Summary), [("", "2回目")]);
        assert_eq!(shown(&context, PartKind::PastSummaries), [("", "1回目")]);
        assert_eq!(
            shown(&context, PartKind::Results),
            [("Bash: b", "command: b\n\n残る結果")]
        );
        assert_eq!(
            shown(&context, PartKind::Skills),
            [("skill_listing", "スキル")]
        );
    }

    #[test]
    fn only_what_was_sent_is_shown() {
        let snapshot = json!({"type": "attachment", "attachment": {"type": "prompt_snapshot",
            "systemPrompt": ["一", "二"],
            "tools": [{"name": "Read", "description": "読む", "schema": {}}]}});
        let hook =
            json!({"type": "attachment", "attachment": {"type": "hook_success", "stdout": "x"}});
        let queued = json!({"type": "attachment", "rendered": [{"content": "届いた: 急いで"}],
            "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": "急いで"}});
        let peer = json!({"type": "attachment", "rendered": [{"content": "別の会話から"}],
            "attachment": {"type": "queued_command", "commandMode": "prompt", "isMeta": true}});
        let files = json!({"type": "attachment", "rendered": [{"content": [{"text": "規約"}]}],
            "attachment": {"type": "instructions", "files": [{"path": "/w/CLAUDE.md"}]}});
        let context = log(&[
            (1, 0, files),
            (2, 1, snapshot),
            (
                3,
                2,
                prompt("直して<system-reminder>\n覚えて\n</system-reminder>"),
            ),
            (4, 3, hook),
            (5, 4, queued),
            (
                6,
                5,
                prompt("<task-notification>終わり</task-notification>"),
            ),
            (7, 6, peer),
        ]);
        assert_eq!(shown(&context, PartKind::System), [("", "一\n\n二")]);
        assert_eq!(shown(&context, PartKind::Tools), [("Read", "読む\n\n{}")]);
        assert_eq!(
            shown(&context, PartKind::Instructions),
            [("/w/CLAUDE.md", "規約")]
        );
        assert_eq!(
            shown(&context, PartKind::Added),
            [
                ("system-reminder", "覚えて"),
                (
                    "task-notification",
                    "<task-notification>終わり</task-notification>"
                ),
                ("queued_command", "別の会話から")
            ]
        );
        assert_eq!(
            shown(&context, PartKind::Messages),
            [("", "直して"), ("急いで", "届いた: 急いで")]
        );
        assert_eq!(context.tokens, None);
    }
}
