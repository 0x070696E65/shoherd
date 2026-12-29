//! OpenCode の会話の、DB の行。
//!
//! 応答1つが、モデルへの依頼1回にあたる。MCP のツールは、`execute` に渡すプログラムの中から呼ばれ、
//! どのサーバーを呼んだかは残らない。ページを読むツールもその中から呼ばれることがあり、URL は
//! プログラムの文から読む。

use std::io;
use std::path::Path;

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use shoherd_core::{Action, Call, Contents, Failure, Millis, ModelCall, PieceKind};

use super::contents::Notes;
use super::{command, web};
use crate::context::{Call as ToolUse, Said, body, readable, title_of};
use crate::made::Writes;
use crate::opencode::{Part, Tokens, bytes, read, split};

/// `session_message` の `data` のうち、応答と圧縮のもの。
#[derive(Deserialize)]
struct Asked {
    model: Option<Model>,
    #[serde(default)]
    time: Times,
    tokens: Option<Tokens>,
    error: Option<Error>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Times {
    streamed: Option<Millis>,
    completed: Option<Millis>,
}

#[derive(Deserialize)]
struct Error {
    #[serde(rename = "type")]
    kind: Option<String>,
    status: Option<u16>,
}

/// 利用者の側から送った文。
#[derive(Default, Deserialize)]
#[serde(default)]
struct Sent {
    text: String,
    description: Option<String>,
}

/// 会話と、そのサブエージェントの会話。同じプロセスが動かす。
const FAMILY: &str = "WITH RECURSIVE family(id) AS (SELECT ?1 UNION \
     SELECT s.id FROM session_v2 s JOIN family f ON s.parent_id = f.id) ";

pub fn calls(place: &Path, since: Millis) -> io::Result<Vec<Call>> {
    let Some((db, id)) = split(place) else {
        return Ok(Vec::new());
    };
    read(db, |db| {
        let mut calls = models(db, id, since)?;
        calls.extend(tools(db, id, since)?);
        Ok(calls)
    })
}

fn models(db: &Connection, id: &str, since: Millis) -> rusqlite::Result<Vec<Call>> {
    let mut query = db.prepare(&format!(
        "{FAMILY} SELECT m.id, m.time_created, m.time_updated, m.type, m.data \
         FROM session_message m JOIN family f ON m.session_id = f.id \
         WHERE m.time_created >= ?2 AND m.type IN ('assistant', 'compaction')"
    ))?;
    let mut rows = query.query((id, since))?;
    let mut calls = Vec::new();
    while let Some(row) = rows.next()? {
        let Ok(asked) = serde_json::from_slice::<Asked>(bytes(row, 4)?) else {
            continue;
        };
        // 圧縮には、終わりの時刻がない。行が最後に書き換わったのが、終わった時になる。
        let is_compaction = row.get_ref(3)?.as_str()? == "compaction";
        let settled = asked.tokens.is_some() || asked.error.is_some();
        let updated_at = (is_compaction && settled).then_some(row.get(2)?);
        let tokens = asked.tokens.unwrap_or_default();
        let count = |tokens: u64| (tokens > 0).then_some(tokens);
        calls.push(Call {
            id: row.get(0)?,
            started_at: row.get(1)?,
            // `completed` は、応答に続くツールが終わった時刻。
            ended_at: asked.time.streamed.or(asked.time.completed).or(updated_at),
            action: Action::Model(ModelCall {
                model: asked.model.map(|model| model.id),
                input: count(tokens.sent()),
                cached: count(tokens.cache.read),
                output: count(tokens.output + tokens.reasoning),
                request_id: None,
                failure: asked.error.map(|error| Failure {
                    status: error.status.filter(|status| *status >= 400),
                    code: error.kind,
                    attempt: None,
                }),
            }),
        });
    }
    Ok(calls)
}

/// ファイルを書くツールが扱ったもの。
pub fn writes(place: &Path) -> io::Result<Writes> {
    let mut writes = Writes::default();
    let Some((db, id)) = split(place) else {
        return Ok(writes);
    };
    let used = read(db, |db| tool_parts(db, id, 0))?;
    for (id, started_at, part) in used {
        for (nth, path) in (0..).zip(created(&part)) {
            let id = format!("{id}:{nth}");
            writes.open(&id, started_at, path);
            if let Some(at) = part.time.completed {
                writes.close(&id, at);
            }
        }
    }
    Ok(writes)
}

/// ツールが新しく書いたファイル。
fn created(part: &Part) -> Vec<&str> {
    let text = |key: &str| part.state.input[key].as_str();
    match part.name.as_str() {
        "write" => text("path").or(text("filePath")).into_iter().collect(),
        "patch" | "apply_patch" => {
            let lines = text("patchText").unwrap_or_default().lines();
            let added = lines.filter_map(|line| line.strip_prefix("*** Add File: "));
            added.map(str::trim).collect()
        }
        _ => Vec::new(),
    }
}

fn tools(db: &Connection, id: &str, since: Millis) -> rusqlite::Result<Vec<Call>> {
    let mut calls = Vec::new();
    for (id, started_at, part) in tool_parts(db, id, since)? {
        let call = |id: String, action: Action| Call {
            id,
            started_at,
            ended_at: part.time.completed,
            action,
        };
        if part.name == "execute" {
            let code = part.state.input["code"].as_str().unwrap_or_default();
            let pages = (0..).zip(pages_in(code));
            calls.extend(pages.map(|(nth, url)| call(format!("{id}:{nth}"), web(false, url))));
        } else if let Some(action) = action(&part.name, &part.state.input) {
            calls.push(call(id, action));
        }
    }
    Ok(calls)
}

/// 使ったツールの、名前と始まりと中身。
fn tool_parts(
    db: &Connection,
    id: &str,
    since: Millis,
) -> rusqlite::Result<Vec<(String, Millis, Part)>> {
    let mut query = db.prepare(&format!(
        "{FAMILY} SELECT p.message_id, p.ordinal, p.time_created, p.data \
         FROM session_part p JOIN family f ON p.session_id = f.id \
         WHERE p.time_created >= ?2 AND p.type = 'tool'"
    ))?;
    let mut rows = query.query((id, since))?;
    let mut parts = Vec::new();
    while let Some(row) = rows.next()? {
        let Ok(part) = serde_json::from_slice::<Part>(bytes(row, 3)?) else {
            continue;
        };
        let id = name_of(&row.get::<_, String>(0)?, row.get(1)?);
        let created_at = row.get(2)?;
        let started_at = part.time.ran.or(part.time.created).unwrap_or(created_at);
        parts.push((id, started_at, part));
    }
    Ok(parts)
}

/// 会話が違えば、ツールの呼び出しの ID は重なることがある。
fn name_of(message: &str, ordinal: i64) -> String {
    format!("{message}:{ordinal}")
}

/// `execute` に渡すプログラムが読むページ。URL を文字のまま書いたものだけが分かる。
fn pages_in(code: &str) -> impl Iterator<Item = &str> {
    code.split("webfetch(").skip(1).filter_map(|rest| {
        let (_, rest) = rest.split_once("url")?;
        let rest = rest.trim_start_matches(['"', '\'', ':', ' ', '\n', '\t']);
        let rest = rest.strip_prefix('`').unwrap_or(rest);
        let (url, _) = rest.split_once(['"', '\'', '`'])?;
        (url.starts_with("http") && !url.contains("${")).then_some(url)
    })
}

fn action(name: &str, input: &Value) -> Option<Action> {
    let text = |key: &str| input[key].as_str();
    match name {
        "shell" => text("command").map(command),
        "webfetch" => text("url").map(|url| web(false, url)),
        "websearch" => Some(web(true, text("query").unwrap_or_default())),
        _ => None,
    }
}

/// `id` のやりとりで送受信した内容。
pub fn contents(place: &Path, id: &str) -> io::Result<Contents> {
    let Some((db, _)) = split(place) else {
        return Ok(Contents::default());
    };
    let message = id.split(':').next().unwrap_or(id);
    // プログラムの中から読んだページには、そのプログラムの内容を出す。
    let whole = id.match_indices(':').nth(1).map_or(id, |(at, _)| &id[..at]);
    let notes = read(db, |db| gather(db, message))?;
    Ok(notes.into_kept(whole))
}

/// 1つ前の応答から、`id` の応答までを読む。
fn gather(db: &Connection, id: &str) -> rusqlite::Result<Notes> {
    let mut query = db.prepare(
        "WITH own AS (SELECT session_id, seq FROM session_message WHERE id = ?1) \
         SELECT m.id, m.type, m.data FROM session_message m JOIN own ON m.session_id = own.session_id \
         WHERE m.seq <= own.seq AND m.seq >= coalesce((SELECT max(b.seq) FROM session_message b \
         WHERE b.session_id = own.session_id AND b.type = 'assistant' AND b.seq < own.seq), 0) \
         ORDER BY m.seq",
    )?;
    let mut notes = Notes::default();
    let mut rows = query.query([id])?;
    while let Some(row) = rows.next()? {
        let message: String = row.get(0)?;
        let kind = row.get_ref(1)?.as_str()?;
        if matches!(kind, "assistant" | "compaction") {
            notes.asked(&message);
            replies(db, &message, &mut notes)?;
        } else if let Ok(sent) = serde_json::from_slice::<Sent>(bytes(row, 2)?)
            && !sent.text.trim().is_empty()
        {
            notes.say(&match kind {
                "user" => Said::own(&sent.text),
                _ => Said::added(sent.description.as_deref(), &sent.text),
            });
        }
    }
    Ok(notes)
}

/// 応答と、そこで使ったツールの結果。
fn replies(db: &Connection, message: &str, notes: &mut Notes) -> rusqlite::Result<()> {
    let mut query = db.prepare_cached(
        "SELECT ordinal, data FROM session_part WHERE message_id = ?1 ORDER BY ordinal",
    )?;
    let mut rows = query.query([message])?;
    while let Some(row) = rows.next()? {
        let Ok(part) = serde_json::from_slice::<Part>(bytes(row, 1)?) else {
            continue;
        };
        match part.kind.as_str() {
            "text" => notes.replied(message, PieceKind::Reply, &part.text),
            "reasoning" => notes.replied(message, PieceKind::Thinking, &part.text),
            "tool" => {
                let tool = tool_use(&part, name_of(message, row.get(0)?));
                notes.called(message, &tool);
                if part.has_ended() {
                    notes.returned(&tool.id, &output(&part));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn tool_use(part: &Part, id: String) -> ToolUse {
    let call = part.call();
    ToolUse {
        id,
        title: title_of(&call.name, call.detail.as_deref()),
        input: readable(&part.state.input),
    }
}

/// ツールの結果。失敗していれば、その理由。
pub(crate) fn output(part: &Part) -> String {
    let (text, _) = body(&part.state.content);
    if text.is_empty() {
        let message = part.state.error["message"].as_str();
        return message.unwrap_or_default().to_owned();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opencode::tests::{Fake, assistant, tool};
    use serde_json::json;

    #[test]
    fn each_reply_is_one_request_and_its_tools_follow() {
        let fake = Fake::new();
        fake.session("a", None, 1000, None);
        fake.message("a", 1, "user", 1000, &json!({"text": "調べて"}));
        fake.message("a", 2, "assistant", 1100, &assistant(1100, Some(1500), 900));
        fake.part("a", 2, 0, 1400, &json!({"type": "text", "text": "見ます"}));
        let page = json!({"url": "https://example.com/a"});
        fake.part("a", 2, 1, 1450, &tool("webfetch", "completed", &page, 1450));
        fake.message("a", 3, "assistant", 2000, &assistant(2000, None, 0));
        // サブエージェントの分も含める。
        fake.session("b", Some("a"), 1460, None);
        fake.message("b", 1, "assistant", 1460, &assistant(1460, Some(1470), 5));
        let run = json!({"command": "curl https://example.com"});
        fake.part("b", 1, 0, 1465, &tool("shell", "running", &run, 1465));

        let mut calls = calls(&fake.place("a"), 1050).unwrap();
        calls.sort_by_key(|call| call.started_at);
        let shown: Vec<_> = calls
            .iter()
            .map(|call| (call.id.as_str(), call.started_at, call.ended_at))
            .collect();
        assert_eq!(
            shown,
            [
                ("a-2", 1100, Some(1500)),
                ("a-2:1", 1450, Some(1550)),
                ("b-1", 1460, Some(1470)),
                ("b-1:0", 1465, None),
                ("a-3", 2000, None),
            ]
        );
        let Action::Model(model) = &calls[0].action else {
            panic!("モデルへの依頼ではない");
        };
        // 送った量には、使い回した分も入る。
        assert_eq!((model.input, model.cached), (Some(1000), Some(100)));
        assert_eq!(calls[1].action, web(false, "https://example.com/a"));
        assert_eq!(calls[3].action, command("curl https://example.com"));
    }

    #[test]
    fn pages_read_by_a_program_are_found_in_its_text() {
        let code = r#"const a = await tools.webfetch({ url: "https://example.com/a", format: "html" });
            const b = await tools.webfetch({format: 'text', "url": 'https://example.net/b'});
            const c = await tools.webfetch({ url: next });
            const d = await tools.webfetch({ url: `https://example.org/${id}` });
            return "webfetch";"#;
        let found: Vec<_> = pages_in(code).collect();
        assert_eq!(found, ["https://example.com/a", "https://example.net/b"]);

        let fake = Fake::new();
        fake.session("a", None, 1000, None);
        fake.message("a", 2, "assistant", 1100, &assistant(1100, Some(1500), 9));
        let run = json!({"code": code});
        fake.part("a", 2, 1, 1450, &tool("execute", "completed", &run, 1450));
        let calls = calls(&fake.place("a"), 1050).unwrap();
        assert_eq!(calls[2].id, "a-2:1:1");
        assert_eq!(calls[2].action, web(false, "https://example.net/b"));
        let found = contents(&fake.place("a"), "a-2:1:1").unwrap();
        assert_eq!(found.received[0].text, "結果");
    }

    #[test]
    fn what_was_exchanged_is_found_by_the_request() {
        let fake = Fake::new();
        fake.session("a", None, 1000, None);
        fake.message("a", 1, "user", 1000, &json!({"text": "調べて"}));
        fake.message("a", 2, "assistant", 1100, &assistant(1100, Some(1500), 9));
        fake.part("a", 2, 0, 1400, &json!({"type": "text", "text": "見ます"}));
        let page = json!({"url": "https://example.com/a"});
        fake.part("a", 2, 1, 1450, &tool("webfetch", "completed", &page, 1450));
        fake.message("a", 3, "synthetic", 1900, &json!({"text": "知らせ"}));
        fake.message("a", 4, "assistant", 2000, &assistant(2000, None, 0));

        let told = |id: &str| {
            let found = contents(&fake.place("a"), id).unwrap();
            let told = |pieces: Vec<shoherd_core::Piece>| -> Vec<_> {
                pieces.into_iter().map(|one| (one.kind, one.text)).collect()
            };
            (told(found.sent), told(found.received))
        };
        let (sent, received) = told("a-2");
        assert_eq!(sent, [(PieceKind::Prompt, "調べて".to_owned())]);
        assert_eq!(received[0], (PieceKind::Reply, "見ます".to_owned()));
        assert_eq!(received[1].0, PieceKind::Call);
        let (sent, received) = told("a-4");
        let result = (PieceKind::Result, "結果".to_owned());
        assert_eq!(sent, [result, (PieceKind::Added, "知らせ".to_owned())]);
        assert!(received.is_empty());
        let (sent, received) = told("a-2:1");
        assert_eq!(sent.len(), 1);
        assert_eq!(received, [(PieceKind::Output, "結果".to_owned())]);
    }
}
