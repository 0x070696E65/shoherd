//! agy と Antigravity の会話。
//!
//! `conversations/<会話 ID>.db` の `gen_metadata` に、応答を作るたびに1行残る。最後の行にだけ、そのとき
//! 送った内容がまるごと入っている。その応答と、それより後のことは、会話ログから足す。
//!
//! 送った内容は protobuf で書かれている。番号の意味は公開されていないので、手元の記録から決めている。

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension;
use serde_json::{Map, Value};
use shoherd_core::{Author, Context, ContextDraft, Harness, Millis, PartKind, Remark, estimate};

use super::{Call, Calls, Said, add_tool, readable, tag, title_of};
use crate::agy::{self, Step, conversation_database, split_request};
use crate::disk::open_log;
use crate::lines::each_line;
use crate::log::parse_time;
use crate::proto::{Record, varint};
use crate::sqlite::{read_any, with_suffix};

/// 会話ログのうち、長い文を省いていないもの。
const FULL: &str = "transcript_full.jsonl";
pub const CHECKPOINT: &str = "CHECKPOINT";

pub fn files(log: &Path) -> Vec<PathBuf> {
    let database = conversation_database(log);
    let changes = database.as_deref().map(|path| with_suffix(path, "-wal"));
    let logs = [log.to_owned(), log.with_file_name(FULL)];
    logs.into_iter().chain(database).chain(changes).collect()
}

pub fn read(log: &Path) -> io::Result<Context> {
    let record = match conversation_database(log).filter(|path| path.exists()) {
        Some(path) => last_record(&path)?,
        None => None,
    };
    let steps = steps(log)?;
    Ok(gather(
        record.as_deref().and_then(Request::read).as_ref(),
        &steps,
    ))
}

/// 会話のすべての発言。圧縮して送られなくなったものも含む。
pub fn remarks(log: &Path) -> io::Result<Vec<Remark>> {
    let mut found = Vec::new();
    for step in steps(log)? {
        let at = time(&step);
        match step.kind.as_str() {
            "USER_INPUT" => {
                let own = said(&step.content).into_iter().filter(|one| one.is_own);
                found.extend(own.map(|one| Remark::new(Author::User, at, &one.text)));
            }
            "PLANNER_RESPONSE" => found.push(Remark::new(Author::Agent, at, &step.content)),
            _ => {}
        }
    }
    Ok(found)
}

fn last_record(database: &Path) -> io::Result<Option<Vec<u8>>> {
    let record = read_any(database, |db| {
        if !db.table_exists(None, "gen_metadata")? {
            return Ok(None);
        }
        let last = "SELECT data FROM gen_metadata ORDER BY idx DESC LIMIT 1";
        db.query_row(last, [], |row| row.get(0)).optional()
    });
    record.map_err(io::Error::other)
}

fn steps(log: &Path) -> io::Result<Vec<Step>> {
    let full = log.with_file_name(FULL);
    let log = if full.exists() { &full } else { log };
    let mut steps = Vec::new();
    each_line(open_log(log)?, |line| {
        steps.extend(serde_json::from_slice::<Step>(line));
    })?;
    Ok(steps)
}

/// 送った内容。
struct Request<'a> {
    sent: Record<'a>,
    /// 返ってきた応答の、会話ログでの番号
    reply: Option<u64>,
}

impl<'a> Request<'a> {
    /// 途中でやめたときなど、送った内容が残っていないことがある。
    fn read(record: &'a [u8]) -> Option<Self> {
        let record = Record::read(record)?;
        let sent = record.record(1)?;
        sent.all(2).next()?;
        let reply = record
            .all(2)
            .next()
            .and_then(|mut steps| varint(&mut steps));
        Some(Self { sent, reply })
    }

    fn limit(&self) -> Option<u64> {
        self.sent.record(9)?.record(10)?.number(4)
    }

    fn tokens(&self) -> Option<u64> {
        let usage = self.sent.record(4)?;
        let counts = [2, 3, 5].map(|id| usage.number(id).unwrap_or_default());
        Some(counts.iter().sum()).filter(|tokens| *tokens > 0)
    }

    fn put_opening(&self, draft: &mut ContextDraft) {
        let sections = self.sent.all(16).filter_map(Record::read);
        let sections: Vec<_> = sections.map(|one| (one.text(1), one.text(2))).collect();
        if sections.is_empty() {
            draft.add(PartKind::System, None, None, &self.sent.text(1));
        }
        for (name, text) in sections {
            // どれも、1つのシステムプロンプトの中にある。
            let kind = match name.as_str() {
                "user_rules" => PartKind::Instructions,
                "skills" | "subagents" | "featured_plugins" => PartKind::Skills,
                _ => PartKind::System,
            };
            draft.add(kind, Some(name), None, &text);
        }
        for tool in self.sent.all(8).filter_map(Record::read) {
            let schema = serde_json::from_str(&tool.text(3)).unwrap_or_default();
            add_tool(draft, tool.text(1), &tool.text(2), &schema);
        }
    }
}

fn gather(request: Option<&Request>, steps: &[Step]) -> Context {
    let mut draft = ContextDraft::default();
    if let Some(request) = request {
        request.put_opening(&mut draft);
    }
    let compactions: Vec<_> = (steps.iter().enumerate())
        .filter(|(_, step)| step.kind == CHECKPOINT)
        .collect();
    let compacted = compactions.last().map(|(at, _)| *at);
    // 返ってきた応答が会話ログにまだなければ、足すものはない。
    let sent = request.map(|request| {
        let is_reply = |step: &Step| request.reply.is_some() && step.step_index == request.reply;
        steps.iter().rposition(is_reply).unwrap_or(steps.len())
    });
    // 送った後に圧縮していれば、送った内容はもう使われない。
    let is_used = sent >= compacted;
    let mut reader = Reader::default();
    if let Some((_, past)) = compactions.split_last() {
        for (_, step) in past {
            draft.add(PartKind::PastSummaries, None, time(step), &step.content);
        }
    }
    let rest = if is_used {
        reader.sent(request, steps, &mut draft);
        sent.unwrap_or_default()
    } else {
        compacted.unwrap_or_default()
    };
    for step in &steps[rest..] {
        reader.step(step, &mut draft);
    }
    reader.calls.put_in(&mut draft);

    let tokens = steps[rest..].iter().rev().find_map(Step::context_tokens);
    let tokens = tokens.or_else(|| request.filter(|_| is_used)?.tokens());
    draft.finish(Harness::Agy, tokens, request.and_then(Request::limit))
}

fn time(step: &Step) -> Option<Millis> {
    step.created_at.as_deref().and_then(parse_time)
}

#[derive(Default)]
struct Reader {
    calls: Calls,
}

impl Reader {
    fn sent(&mut self, request: Option<&Request>, steps: &[Step], draft: &mut ContextDraft) {
        let times: HashMap<_, _> = steps
            .iter()
            .filter_map(|step| Some((step.step_index?, time(step)?)))
            .collect();
        let messages = request.into_iter().flat_map(|request| request.sent.all(2));
        for message in messages.filter_map(Record::read) {
            let at = message.number(18).and_then(|step| times.get(&step));
            let (at, text) = (at.copied(), message.text(3));
            match message.number(2) {
                Some(1) => put_said(&text, at, draft),
                Some(2) => {
                    let calls = message.all(6).filter_map(Record::read);
                    let calls = calls.map(|call| {
                        let args = serde_json::from_str(&call.text(3)).unwrap_or_default();
                        let name = call.text(2);
                        (call.text(1), agy::Call { name, args })
                    });
                    self.replied(&text, &message.text(11), calls, at, draft);
                }
                _ => self.calls.answer(&message.text(7), text),
            }
        }
    }

    fn step(&mut self, step: &Step, draft: &mut ContextDraft) {
        let (at, text) = (time(step), &step.content);
        match step.kind.as_str() {
            "USER_INPUT" | "SYSTEM_MESSAGE" => put_said(text, at, draft),
            CHECKPOINT => draft.add(PartKind::Summary, None, at, text),
            "PLANNER_RESPONSE" => {
                let calls = step.tool_calls.iter().map(|call| (String::new(), call));
                self.replied(text, &step.thinking, calls, at, draft);
            }
            _ => self.calls.answer_next(text.clone()),
        }
    }

    fn replied(
        &mut self,
        text: &str,
        thinking: &str,
        calls: impl Iterator<Item = (String, impl std::borrow::Borrow<agy::Call>)>,
        at: Option<Millis>,
        draft: &mut ContextDraft,
    ) {
        draft.weigh(PartKind::Remarks, estimate(thinking));
        if !text.trim().is_empty() {
            draft.add_remark(Author::Agent, None, at, text);
        }
        for (id, call) in calls {
            self.calls.push(shown(id, call.borrow()), at);
        }
    }
}

pub fn shown(id: String, call: &agy::Call) -> Call {
    let value = |name: &String, value: &Value| call.arg(name).map_or(value.clone(), Value::String);
    let input: Map<_, _> = (call.args.iter())
        .map(|(name, one)| (name.clone(), value(name, one)))
        .collect();
    Call {
        id,
        title: title_of(&call.name, call.summary().detail.as_deref()),
        input: readable(&Value::Object(input)),
    }
}

/// 利用者の側から送った文。利用者の指示には、時刻や設定の変更などが付いている。
pub fn said(text: &str) -> Vec<Said> {
    let added = |text| Said::added(tag(text), text);
    if text.contains("<SYSTEM_MESSAGE>") {
        return vec![added(text)];
    }
    let (request, rest) = split_request(text).unwrap_or((text, ""));
    let rest = Some(rest.trim()).filter(|rest| !rest.is_empty());
    let own = Said::own(request.trim());
    rest.map(added).into_iter().chain([own]).collect()
}

fn put_said(text: &str, at: Option<Millis>, draft: &mut ContextDraft) {
    if text.trim_start().starts_with("<CONTEXT_SUMMARY>") {
        return draft.add(PartKind::Summary, None, at, text);
    }
    for one in said(text) {
        one.put_in(at, draft);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{leaves, shown};
    use super::*;
    use crate::proto::tests::{field, number};
    use rusqlite::Connection;
    use serde_json::json;
    use std::fs;

    const ID: &str = "00000000-0000-0000-0000-0000000000a1";

    fn message(source: u64, step: u64, text: &str, more: &[Vec<u8>]) -> Vec<u8> {
        let fields = [number(2, source), field(3, text), number(18, step)];
        field(2, [fields.concat(), more.concat()].concat())
    }

    /// 応答を作ったときの記録。`reply` は、返ってきた応答の番号。
    fn record(messages: &[Vec<u8>], reply: u8) -> Vec<u8> {
        let section = |name: &str, text: &str| field(16, [field(1, name), field(2, text)].concat());
        let tool = [field(1, "view_file"), field(2, "読む"), field(3, "{}")].concat();
        let limit = field(9, field(10, number(4, 256_000)));
        let usage = field(4, [number(2, 100), number(3, 5), number(5, 900)].concat());
        let sent = [
            field(1, "全体"),
            messages.concat(),
            usage,
            field(8, tool),
            limit,
            section("identity", "役割"),
            section("user_rules", "規約"),
            section("skills", "スキル"),
            section("guidelines", "進め方"),
        ];
        [field(1, sent.concat()), field(2, [reply])].concat()
    }

    fn step(index: u64, kind: &str, content: &str) -> Value {
        let time = format!("2026-12-24T01:00:{index:02}Z");
        json!({"step_index": index, "type": kind, "status": "DONE", "created_at": time,
               "content": content})
    }

    fn context(records: &[Vec<u8>], steps: &[Value]) -> Context {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir
            .path()
            .join(format!("antigravity-cli/brain/{ID}/.system_generated/logs"));
        fs::create_dir_all(&logs).unwrap();
        let lines: String = steps.iter().map(|step| format!("{step}\n")).collect();
        fs::write(logs.join(FULL), lines).unwrap();
        let log = logs.join("transcript.jsonl");
        if !records.is_empty() {
            let database = conversation_database(&log).unwrap();
            fs::create_dir_all(database.parent().unwrap()).unwrap();
            let db = Connection::open(database).unwrap();
            db.execute_batch("CREATE TABLE gen_metadata (idx, data)")
                .unwrap();
            for (at, record) in (0i64..).zip(records) {
                db.execute("INSERT INTO gen_metadata VALUES (?, ?)", (at, record))
                    .unwrap();
            }
        }
        read(&log).unwrap()
    }

    const PROMPT: &str = "<USER_REQUEST>\n直して\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\n時刻\n</ADDITIONAL_METADATA>";

    fn sent() -> Vec<Vec<u8>> {
        let args = r#"{"AbsolutePath":"/a.rs"}"#;
        let call = field(
            6,
            [field(1, "c1"), field(2, "view_file"), field(3, args)].concat(),
        );
        vec![
            message(1, 0, PROMPT, &[]),
            message(2, 1, "", &[call]),
            message(4, 2, "全文", &[field(7, "c1")]),
        ]
    }

    const OPENING: [(PartKind, &str, &str); 4] = [
        (PartKind::System, "identity", "役割"),
        (PartKind::System, "guidelines", "進め方"),
        (PartKind::Instructions, "user_rules", "規約"),
        (PartKind::Skills, "skills", "スキル"),
    ];

    #[test]
    fn the_last_request_and_what_came_after_it_are_joined() {
        let mut waiting = step(5, "PLANNER_RESPONSE", "");
        waiting["tool_calls"] = json!([{"name": "run_command", "args": {"CommandLine": "\"ls\""}}]);
        let steps = [
            step(0, "USER_INPUT", PROMPT),
            step(1, "PLANNER_RESPONSE", ""),
            step(2, "GENERIC", "途中まで"),
            step(3, "PLANNER_RESPONSE", "直しました。"),
            step(4, "USER_INPUT", "<USER_REQUEST>\n次も\n</USER_REQUEST>"),
            waiting,
        ];
        // 前の行には、送った内容が残らない。
        let old = field(1, number(3, 1));
        let context = context(&[old, record(&sent(), 3)], &steps);
        assert_eq!((context.tokens, context.limit), (Some(1005), Some(256_000)));
        assert_eq!(
            context.parts[0].entries[0].title.as_deref(),
            Some("view_file")
        );
        let mut expected = OPENING.to_vec();
        expected.extend([
            (PartKind::Remarks, "", "直して"),
            (PartKind::Remarks, "", "直しました。"),
            (PartKind::Remarks, "", "次も"),
            (
                PartKind::Results,
                "view_file: /a.rs",
                "AbsolutePath: /a.rs\n\n全文",
            ),
            (PartKind::Results, "run_command: ls", "CommandLine: ls"),
            (
                PartKind::Added,
                "ADDITIONAL_METADATA",
                "<ADDITIONAL_METADATA>\n時刻\n</ADDITIONAL_METADATA>",
            ),
        ]);
        assert_eq!(shown(&context), expected);
        let remarks = leaves(&context).find(|one| one.kind == PartKind::Remarks);
        assert!(remarks.unwrap().entries.iter().all(|one| one.at.is_some()));
    }

    #[test]
    fn a_compaction_replaces_what_was_sent_before_it() {
        let mut steps = vec![
            step(0, "USER_INPUT", PROMPT),
            step(1, CHECKPOINT, "1回目"),
            step(3, "PLANNER_RESPONSE", "直しました。"),
        ];
        let summary = "<CONTEXT_SUMMARY>\n1回目\n</CONTEXT_SUMMARY>";
        let record = record(&[message(1, 1, summary, &[])], 3);
        let mut expected = OPENING.to_vec();
        expected.push((PartKind::Summary, "", summary));
        expected.push((PartKind::Remarks, "", "直しました。"));
        assert_eq!(
            shown(&context(std::slice::from_ref(&record), &steps)),
            expected
        );

        // 圧縮した後の応答がまだなければ、送った内容は古い。
        steps.push(step(4, CHECKPOINT, "2回目"));
        let context = context(&[record], &steps);
        let mut expected = OPENING.to_vec();
        expected.push((PartKind::Summary, "", "2回目"));
        expected.push((PartKind::PastSummaries, "", "1回目"));
        assert_eq!(shown(&context), expected);
        assert_eq!(context.tokens, None);
    }

    #[test]
    fn the_log_alone_tells_the_conversation() {
        let notice = "お知らせ\n<SYSTEM_MESSAGE>\n終わった\n</SYSTEM_MESSAGE>";
        let mut reply = step(2, "PLANNER_RESPONSE", "直しました。");
        reply["input_tokens"] = json!(30);
        let steps = [
            step(0, "USER_INPUT", PROMPT),
            step(1, "SYSTEM_MESSAGE", notice),
            reply,
        ];
        let context = context(&[], &steps);
        assert_eq!((context.tokens, context.limit), (Some(30), None));
        let kinds: Vec<_> = leaves(&context).map(|one| (one.kind, one.count)).collect();
        assert_eq!(
            kinds,
            [
                (PartKind::Tools, 0),
                (PartKind::System, 0),
                (PartKind::Remarks, 2),
                (PartKind::Added, 2)
            ]
        );
    }
}
