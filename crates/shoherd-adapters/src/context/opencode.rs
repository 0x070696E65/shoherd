//! OpenCode の会話。
//!
//! 指示ファイルやスキルの説明は、会話とは別に、始めに渡した値がそのまま残る。システムプロンプトと
//! ツールの定義は残らない。

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::Deserialize;
use serde_json::Value;
use shoherd_core::{Author, Context, ContextDraft, Harness, Millis, PartKind, Remark, estimate};

use super::{Call, Calls, readable, title_of};
use crate::calls::opencode_output;
use crate::opencode::{Part, Tokens, bytes, read as read_database, split};
use crate::sqlite::with_suffix;

pub fn files(place: &Path) -> Vec<PathBuf> {
    let Some((db, _)) = split(place) else {
        return Vec::new();
    };
    vec![db.to_owned(), with_suffix(db, "-wal")]
}

pub fn read(place: &Path) -> io::Result<Context> {
    let Some((db, id)) = split(place) else {
        return Ok(ContextDraft::default().finish(Harness::OpenCode, None, None));
    };
    let (draft, tokens) = read_database(db, |db| gather(db, id))?;
    Ok(draft.finish(Harness::OpenCode, tokens, None))
}

/// 会話のすべての発言。圧縮して送られなくなったものも含む。
pub fn remarks(place: &Path) -> io::Result<Vec<Remark>> {
    let Some((db, id)) = split(place) else {
        return Ok(Vec::new());
    };
    read_database(db, |db| {
        let mut query = db.prepare(
            "SELECT m.time_created, m.type, m.data, p.data FROM session_message m \
             LEFT JOIN session_part p ON p.message_id = m.id AND m.type = 'assistant' \
             WHERE m.session_id = ?1 AND m.type IN ('user', 'assistant') ORDER BY m.seq, p.ordinal",
        )?;
        let mut rows = query.query([id])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let (at, kind): (Millis, String) = (row.get(0)?, row.get(1)?);
            if kind == "user" {
                let data = serde_json::from_slice::<Message>(bytes(row, 2)?).unwrap_or_default();
                found.push(Remark::new(Author::User, Some(at), &data.text));
            } else if row.get_ref(3)? != ValueRef::Null
                && let Ok(part) = serde_json::from_slice::<Part>(bytes(row, 3)?)
                && part.kind == "text"
            {
                found.push(Remark::new(Author::Agent, Some(at), &part.text));
            }
        }
        Ok(found)
    })
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    text: String,
    description: Option<String>,
    summary: String,
    status: String,
    tokens: Option<Tokens>,
}

/// 指示ファイル1つ。
#[derive(Deserialize)]
struct Rules {
    path: String,
    content: String,
}

fn gather(db: &Connection, id: &str) -> rusqlite::Result<(ContextDraft, Option<u64>)> {
    let mut draft = ContextDraft::default();
    add_instructions(db, id, &mut draft)?;

    let mut query = db.prepare(
        "SELECT id, type, time_created, data FROM session_message WHERE session_id = ?1 ORDER BY seq",
    )?;
    let mut rows = query.query([id])?;
    let mut sent = Vec::new();
    let mut summaries = Vec::new();
    while let Some(row) = rows.next()? {
        let (message, kind): (String, String) = (row.get(0)?, row.get(1)?);
        let at: Millis = row.get(2)?;
        let data = serde_json::from_slice::<Message>(bytes(row, 3)?).unwrap_or_default();
        if kind == "compaction" && data.status == "completed" {
            // これより前のものは、要約に置き換わった。
            sent.clear();
            summaries.push((at, data.summary));
        } else {
            sent.push((message, kind, at, data));
        }
    }
    let last = summaries.pop();
    for (at, summary) in summaries {
        draft.add(PartKind::PastSummaries, None, Some(at), &summary);
    }
    if let Some((at, summary)) = last {
        draft.add(PartKind::Summary, None, Some(at), &summary);
    }

    let mut calls = Calls::default();
    let mut tokens = None;
    for (message, kind, at, data) in sent {
        match kind.as_str() {
            "user" => draft.add_remark(Author::User, None, Some(at), &data.text),
            "assistant" => {
                let total = data.tokens.map(Tokens::total);
                tokens = total.filter(|total| *total > 0).or(tokens);
                add_reply(db, &message, at, &mut draft, &mut calls)?;
            }
            _ if !data.text.trim().is_empty() => {
                draft.add(PartKind::Added, data.description, Some(at), &data.text);
            }
            _ => {}
        }
    }
    calls.put_in(&mut draft);
    Ok((draft, tokens))
}

/// 始めに渡した、指示ファイル、スキルの説明、作業環境など。
fn add_instructions(db: &Connection, id: &str, draft: &mut ContextDraft) -> rusqlite::Result<()> {
    let mut query = db.prepare(
        "SELECT i.key, b.value FROM instruction_state s, json_each(s.current_values) i \
         JOIN instruction_blob b ON b.hash = i.value WHERE s.session_id = ?1",
    )?;
    let mut rows = query.query([id])?;
    let mut found = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let value = serde_json::from_slice::<Value>(bytes(row, 1)?).unwrap_or_default();
        found.insert(row.get::<_, String>(0)?, value);
    }
    for (key, value) in found {
        let name = key.strip_prefix("core/").unwrap_or(&key).to_owned();
        if name.ends_with("instructions")
            && let Ok(files) = serde_json::from_value::<Vec<Rules>>(value.clone())
        {
            for Rules { path, content } in files {
                draft.add(PartKind::Instructions, Some(path), None, &content);
            }
        } else {
            draft.add(PartKind::Skills, Some(name), None, &told(&value));
        }
    }
    Ok(())
}

/// 値を、読める文にする。
fn told(value: &Value) -> String {
    match value {
        Value::Array(items) => items.iter().map(told).collect::<Vec<_>>().join("\n\n"),
        value => readable(value),
    }
}

fn add_reply(
    db: &Connection,
    message: &str,
    at: Millis,
    draft: &mut ContextDraft,
    calls: &mut Calls,
) -> rusqlite::Result<()> {
    let mut query =
        db.prepare_cached("SELECT data FROM session_part WHERE message_id = ?1 ORDER BY ordinal")?;
    let mut rows = query.query([message])?;
    while let Some(row) = rows.next()? {
        let Ok(part) = serde_json::from_slice::<Part>(bytes(row, 0)?) else {
            continue;
        };
        match part.kind.as_str() {
            "text" if !part.text.trim().is_empty() => {
                draft.add_remark(Author::Agent, None, Some(at), &part.text);
            }
            "reasoning" => draft.weigh(PartKind::Remarks, estimate(&part.text)),
            "tool" => {
                let used = part.call();
                let call = Call {
                    id: part.id.clone(),
                    title: title_of(&used.name, used.detail.as_deref()),
                    input: readable(&part.state.input),
                };
                calls.push(call, part.time.created.or(Some(at)));
                calls.answer(&part.id, opencode_output(&part));
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use crate::opencode::tests::{Fake, assistant, tool};
    use serde_json::json;

    #[test]
    fn what_was_sent_is_sorted_by_kind() {
        let fake = Fake::new();
        fake.session("a", None, 1000, Some(3000));
        fake.instruct(
            "a",
            "core/instructions",
            &json!([{"path": "/w/AGENTS.md", "content": "規約"}]),
        );
        fake.instruct("a", "core/skill-guidance", &json!([{"name": "review"}]));
        fake.message("a", 1, "user", 1000, &json!({"text": "直して"}));
        fake.message("a", 2, "assistant", 1100, &assistant(1100, Some(1200), 50));
        let file = json!({"path": "a.rs"});
        fake.part("a", 2, 0, 1150, &tool("read", "completed", &file, 1150));
        fake.part("a", 2, 1, 1190, &json!({"type": "text", "text": "直した"}));
        fake.message("a", 3, "synthetic", 1300, &json!({"text": "知らせ"}));

        let context = read(&fake.place("a")).unwrap();
        assert_eq!(
            shown(&context),
            [
                (PartKind::System, "", ""),
                (PartKind::Instructions, "/w/AGENTS.md", "規約"),
                (PartKind::Skills, "skill-guidance", "name: review"),
                (PartKind::Remarks, "", "直して"),
                (PartKind::Remarks, "", "直した"),
                (PartKind::Results, "read: a.rs", "path: a.rs\n\n結果"),
                (PartKind::Added, "", "知らせ"),
            ][1..]
        );
        assert_eq!(context.tokens, Some(155));
    }

    #[test]
    fn only_what_follows_the_last_summary_is_sent() {
        let fake = Fake::new();
        fake.session("a", None, 1000, Some(3000));
        let done = |text: &str| json!({"status": "completed", "summary": text});
        fake.message("a", 1, "user", 1000, &json!({"text": "昔"}));
        fake.message("a", 2, "compaction", 1100, &done("古い要約"));
        fake.message("a", 3, "assistant", 1200, &assistant(1200, Some(1300), 50));
        fake.message("a", 4, "compaction", 1400, &done("要約"));
        fake.message("a", 5, "compaction", 1500, &json!({"status": "failed"}));
        fake.message("a", 6, "user", 1600, &json!({"text": "続けて"}));

        fake.part("a", 3, 0, 1250, &json!({"type": "text", "text": "直した"}));
        let remarks = remarks(&fake.place("a")).unwrap();
        let said: Vec<_> = remarks
            .iter()
            .map(|one| (one.author, one.text.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (Author::User, "昔"),
                (Author::Agent, "直した"),
                (Author::User, "続けて"),
            ]
        );

        let context = read(&fake.place("a")).unwrap();
        assert_eq!(
            shown(&context),
            [
                (PartKind::Summary, "", "要約"),
                (PartKind::Remarks, "", "続けて"),
                (PartKind::PastSummaries, "", "古い要約"),
            ]
        );
        assert_eq!(
            context.tokens, None,
            "圧縮した後の量は、次の応答まで分からない"
        );
    }
}
