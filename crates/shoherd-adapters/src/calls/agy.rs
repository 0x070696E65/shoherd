//! agy と Antigravity の会話ログ。
//!
//! 応答の行の時刻は、作り始めたとき。作り終えるまでの長さは、会話ログではなく DB にある。

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use shoherd_core::{Action, Call, Failure, Millis, ModelCall, PieceKind};

use super::{Book, CallParser, command, status_in, web};
use crate::agy::{self, Step};
use crate::context::Said;
use crate::context::agy::{CHECKPOINT, said, shown};
use crate::log::parse_time;
use crate::proto::{Record, varint};
use crate::sqlite::{read_any, with_suffix};

#[derive(Default)]
pub struct Parser {
    book: Book,
    /// 応答を待っている依頼の、名前と始まり
    asked: Option<(String, Millis)>,
    /// まだ終わっていないツール。外と通信しないものも含む
    tools: Vec<String>,
    /// 始まった時刻が、まだ書かれていないツールの数
    waiting: usize,
}

fn name_of(step: u64) -> String {
    format!("step-{step}")
}

fn action(call: &agy::Call) -> Option<Action> {
    let arg = |name: &str| call.arg(name).unwrap_or_default();
    match call.name.as_str() {
        "run_command" => Some(command(&arg("CommandLine"))),
        "search_web" => Some(web(true, &arg("query"))),
        "read_url_content" => Some(web(false, &arg("Url"))),
        "call_mcp_tool" => Some(Action::Mcp {
            server: arg("ServerName"),
            tool: arg("ToolName"),
        }),
        name => super::mcp(name),
    }
}

impl CallParser for Parser {
    fn push(&mut self, line: &[u8]) {
        let Ok(step) = serde_json::from_slice::<Step>(line) else {
            return;
        };
        let at = step.created_at.as_deref().and_then(parse_time);
        let Some((index, at)) = step.step_index.zip(at) else {
            return;
        };
        match step.kind.as_str() {
            "PLANNER_RESPONSE" => {
                self.close_tools(at);
                self.answered(&step, index, at);
            }
            "ERROR_MESSAGE" => {
                let started_at = self.asked.take().map_or(at, |(_, at)| at);
                let call = ModelCall {
                    failure: Some(Failure {
                        status: (step.error_code.as_ref())
                            .and_then(|code| status_in(&code.to_string())),
                        ..Failure::default()
                    }),
                    ..ModelCall::default()
                };
                let id = name_of(index);
                self.book.open(&id, started_at, Action::Model(call));
                self.book.close(&id, at);
                self.asked = Some((name_of(index + 1), at));
            }
            "USER_INPUT" | "SYSTEM_MESSAGE" | CHECKPOINT => {
                if let Some(notes) = &mut self.book.notes {
                    match step.kind == CHECKPOINT {
                        true => notes.say(&Said::added(None, &step.content)),
                        false => said(&step.content).iter().for_each(|one| notes.say(one)),
                    }
                }
                self.asked = Some((name_of(index + 1), at));
            }
            _ => {
                self.started(&step, at);
                self.asked = Some((name_of(index + 1), at));
            }
        }
    }

    fn collect(&self, calls: &mut Vec<Call>) {
        self.book.collect(calls);
        if let Some((id, started_at)) = &self.asked {
            calls.push(Call {
                id: id.clone(),
                started_at: *started_at,
                ended_at: None,
                action: Action::Model(ModelCall::default()),
            });
        }
    }

    fn book(&mut self) -> &mut Book {
        &mut self.book
    }

    fn waiting(&self) -> Option<String> {
        self.asked.as_ref().map(|(id, _)| id.clone())
    }
}

impl Parser {
    fn answered(&mut self, step: &Step, index: u64, at: Millis) {
        self.asked = None;
        let id = name_of(index);
        let call = ModelCall {
            model: step.model.clone(),
            input: Some(step.input_tokens + step.cache_read_tokens),
            cached: Some(step.cache_read_tokens),
            output: Some(step.output_tokens),
            ..ModelCall::default()
        };
        self.book.open(&id, at, Action::Model(call));
        if let Some(notes) = &mut self.book.notes {
            if !step.thinking.is_empty() {
                notes.replied(&id, PieceKind::Thinking, &step.thinking);
            }
            notes.replied(&id, PieceKind::Reply, &step.content);
        }
        for (number, call) in step.tool_calls.iter().enumerate() {
            let tool = format!("{id}-{number}");
            if let Some(action) = action(call) {
                self.book.open(&tool, at, action);
            }
            if call.name.contains("write")
                && let Some(path) = call.arg("TargetFile")
            {
                self.book.wrote(&tool, at, &path);
            }
            if let Some(notes) = &mut self.book.notes {
                notes.called(&id, &shown(tool.clone(), call));
            }
            self.tools.push(tool);
        }
        self.waiting = self.tools.len();
    }

    /// ツールを動かし始めた。その前の応答は、もう終わっている。
    fn started(&mut self, step: &Step, at: Millis) {
        if self.waiting == 0 {
            return;
        }
        let id = &self.tools[self.tools.len() - self.waiting];
        if let Some(call) = self.book.calls.get_mut(id) {
            call.started_at = at;
        }
        if let Some(notes) = &mut self.book.notes {
            notes.returned(id, &step.content);
        }
        self.waiting -= 1;
    }

    fn close_tools(&mut self, at: Millis) {
        for id in std::mem::take(&mut self.tools) {
            self.book.close(&id, at);
        }
        self.waiting = 0;
    }
}

/// 会話の中身が変わったかを見分けるファイル。
pub fn files(log: &Path) -> Vec<PathBuf> {
    let database = agy::conversation_database(log);
    let changes = database.as_deref().map(|path| with_suffix(path, "-wal"));
    database.into_iter().chain(changes).collect()
}

/// DB にある長さから、応答の終わりを補う。
pub fn finish(log: &Path, calls: &mut [Call]) -> io::Result<()> {
    let Some(database) = agy::conversation_database(log).filter(|path| path.exists()) else {
        return Ok(());
    };
    let records = read_any(&database, |db| {
        if !db.table_exists(None, "gen_metadata")? {
            return Ok(Vec::new());
        }
        let mut query = db.prepare("SELECT data FROM gen_metadata")?;
        let records = query.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        let found = records.map(|record| Ok(took(&record?)));
        found.collect::<rusqlite::Result<Vec<_>>>()
    });
    let took: HashMap<String, Millis> = records
        .map_err(io::Error::other)?
        .into_iter()
        .flatten()
        .map(|(step, length)| (name_of(step), length))
        .collect();
    for call in calls {
        if call.ended_at.is_none() {
            call.ended_at = took.get(&call.id).map(|length| call.started_at + length);
        }
    }
    Ok(())
}

/// 応答の番号と、作るのにかかった時間。
fn took(record: &[u8]) -> Option<(u64, Millis)> {
    let record = Record::read(record)?;
    let step = varint(&mut record.all(2).next()?)?;
    let sent = record.record(1)?;
    let length = |id| {
        let length = sent.record(id)?;
        let part = |id| length.number(id).unwrap_or_default();
        Millis::try_from(part(1) * 1000 + part(2) / 1_000_000).ok()
    };
    let lengths = [11, 12].map(length);
    let known = lengths.iter().any(Option::is_some);
    known.then(|| (step, lengths.into_iter().flatten().sum()))
}

#[cfg(test)]
mod tests {
    use super::super::tests::parsed;
    use super::*;
    use serde_json::{Value, json};
    use shoherd_core::Harness;

    fn step(index: u64, second: u32, kind: &str, more: &Value) -> String {
        let at = format!("1970-01-01T00:00:{second:02}Z");
        let mut step =
            json!({"step_index": index, "type": kind, "status": "DONE", "created_at": at});
        for (name, value) in more.as_object().unwrap() {
            step[name] = value.clone();
        }
        step.to_string()
    }

    #[test]
    fn tools_run_between_two_replies() {
        let run = json!({"name": "run_command", "args": {"CommandLine": "\"git push\""}});
        let answer = json!({
            "model": "m1", "input_tokens": 10, "cache_read_tokens": 90, "output_tokens": 4,
            "tool_calls": [run],
        });
        let lines = [
            step(0, 1, "USER_INPUT", &json!({})),
            step(1, 2, "ERROR_MESSAGE", &json!({"error_code": 503})),
            step(2, 4, "PLANNER_RESPONSE", &answer),
            step(3, 7, "GENERIC", &json!({})),
            step(4, 9, "PLANNER_RESPONSE", &json!({"model": "m1"})),
            step(5, 20, "USER_INPUT", &json!({})),
        ];
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        let found = parsed(Harness::Agy, &lines);
        let times: Vec<_> = found.iter().map(|(start, end, _)| (*start, *end)).collect();
        let expected = [
            (1000, Some(2000)),
            (4000, None),
            (7000, Some(9000)),
            (9000, None),
            (20_000, None),
        ];
        assert_eq!(times, expected);
        assert!(found[0].2.has_failed());
        assert_eq!(found[2].2, command("git push"));
        let Action::Model(call) = &found[1].2 else {
            panic!("モデルへの依頼ではない");
        };
        assert_eq!(
            (call.input, call.cached, call.output),
            (Some(100), Some(90), Some(4))
        );
    }
}
