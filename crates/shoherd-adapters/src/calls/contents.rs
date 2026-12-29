//! 1つのやりとりで、送った内容と受け取った内容。一覧では使わず、詳しく見るときだけ集める。

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::Path;

use shoherd_core::{Action, Call, Contents, Harness, Millis, Piece, PieceKind};

use super::{CallParser, CallReader, opencode, parser, start_of};
use crate::context::{Call as ToolUse, Said};
use crate::discover::modified_at;
use crate::lines::{next_line_start, read_lines};

/// 送った内容は、依頼より前に書かれている。長く動いたツールの始まりも、これだけ前から探す。
const BEFORE: Millis = 30 * 60_000;
/// 一度に読む量。
const STEP: u64 = 4 * 1024 * 1024;

/// 分けて届く文を、これより長くは溜めない（バイト）。画面に出すのは始めだけ
const LONG: usize = 64 * 1024;

/// 時刻で依頼に結び付けるもの。
struct Timed {
    at: Millis,
    kind: PieceKind,
    title: Option<String>,
    /// 伏せる前の文。秘密情報が2つに分かれて届くことがあるので、つなぎ終えてから伏せる
    text: String,
}

/// 読みながら集めるもの。
#[derive(Default)]
pub struct Notes {
    /// 次の依頼で送るもの
    next: Vec<Piece>,
    /// 最後の依頼で送ったもの
    last: Vec<Piece>,
    kept: HashMap<String, Contents>,
    /// ツールの呼び出しの見出し
    titles: HashMap<String, String>,
    /// 依頼とは別のファイルにあり、時刻で結び付けるもの
    timed: Vec<Timed>,
}

impl Notes {
    /// `id` の依頼を送った。
    pub fn asked(&mut self, id: &str) {
        // 同じ依頼をやり直すときは、新しく書かれるものがない。
        if !self.next.is_empty() {
            self.last = std::mem::take(&mut self.next);
        }
        self.of(id).sent = self.last.clone();
    }

    /// `id` のやりとりについて集めたもの。
    pub fn into_kept(mut self, id: &str) -> Contents {
        self.kept.remove(id).unwrap_or_default()
    }

    /// `id` の依頼で、会話を始めから送ったか。
    pub fn sent_whole(&mut self, id: &str, is_whole: bool) {
        self.of(id).is_whole = Some(is_whole);
    }

    fn of(&mut self, id: &str) -> &mut Contents {
        self.kept.entry(id.to_owned()).or_default()
    }

    pub fn say(&mut self, said: &Said) {
        let kind = if said.is_own {
            PieceKind::Prompt
        } else {
            PieceKind::Added
        };
        let piece = Piece::new(kind, said.title.as_deref(), &said.text);
        self.next.push(piece);
    }

    /// `id` の応答の一部。
    pub fn replied(&mut self, id: &str, kind: PieceKind, text: &str) {
        if kind == PieceKind::Thinking || !text.trim().is_empty() {
            self.of(id).received.push(Piece::new(kind, None, text));
        }
    }

    /// `id` の応答で、ツールが呼ばれた。
    pub fn called(&mut self, id: &str, tool: &ToolUse) {
        let piece = Piece::new(PieceKind::Call, Some(&tool.title), input_of(tool));
        self.of(id).received.push(piece);
        self.used(tool);
    }

    /// ツールを使った。
    pub fn used(&mut self, tool: &ToolUse) {
        let known = self.titles.insert(tool.id.clone(), tool.title.clone());
        if known.is_none() {
            self.passed(&tool.id, None, &tool.input);
        }
    }

    /// ツールの結果。次の依頼で送る。
    pub fn returned(&mut self, tool: &str, text: &str) {
        self.gave(tool, None, text);
        let title = self.titles.get(tool).map(String::as_str);
        self.next.push(Piece::new(PieceKind::Result, title, text));
    }

    /// `id` のツールに渡したもの。
    pub fn passed(&mut self, id: &str, title: Option<&str>, text: &str) {
        let piece = Piece::new(PieceKind::Input, title, text);
        self.of(id).sent.push(piece);
    }

    /// `id` のツールから返ったもの。
    pub fn gave(&mut self, id: &str, title: Option<&str>, text: &str) {
        let piece = Piece::new(PieceKind::Output, title, text);
        self.of(id).received.push(piece);
    }

    pub fn say_at(&mut self, at: Millis, kind: PieceKind, text: &str) {
        match self.timed.last_mut() {
            // 1つの文が、いくつにも分かれて届く。
            Some(last) if last.kind == kind => {
                if last.text.len() < LONG {
                    last.text.push_str(text);
                }
            }
            _ => self.keep_at(at, kind, None, text),
        }
    }

    pub fn call_at(&mut self, at: Millis, tool: &ToolUse) {
        self.keep_at(
            at,
            PieceKind::Call,
            Some(tool.title.clone()),
            input_of(tool),
        );
        self.used(tool);
    }

    pub fn return_at(&mut self, at: Millis, tool: &str, text: &str) {
        self.gave(tool, None, text);
        let title = self.titles.get(tool).cloned();
        self.keep_at(at, PieceKind::Result, title, text);
    }

    fn keep_at(&mut self, at: Millis, kind: PieceKind, title: Option<String>, text: &str) {
        let text = text.to_owned();
        self.timed.push(Timed {
            at,
            kind,
            title,
            text,
        });
    }

    /// 時刻から、`asked_at` の依頼のものを選ぶ。
    fn between(self, before: Millis, asked_at: Millis, after: Millis) -> Contents {
        let mut found = Contents::default();
        for Timed {
            at,
            kind,
            title,
            text,
        } in self.timed
        {
            let is_sent = matches!(kind, PieceKind::Prompt | PieceKind::Result);
            let (list, is_near) = if is_sent {
                (&mut found.sent, before < at && at <= asked_at)
            } else {
                (&mut found.received, asked_at <= at && at < after)
            };
            if is_near {
                list.push(Piece::new(kind, title.as_deref(), &text));
            }
        }
        found
    }
}

/// 呼び出しに出す引数。見出しにあるときは、繰り返さない。
fn input_of(tool: &ToolUse) -> &str {
    if tool.title.contains(": ") {
        ""
    } else {
        &tool.input
    }
}

/// `id` のやりとりで送受信した内容。`at` は、そのやりとりがあった時刻
///
/// 記録に残っていなければ、空になる。
pub fn read_contents(harness: Harness, log: &Path, id: &str, at: Millis) -> io::Result<Contents> {
    if harness == Harness::OpenCode {
        return opencode::contents(log, id);
    }
    let mut parsers = Vec::new();
    for path in CallReader::new(harness, log.to_owned()).logs() {
        // サブエージェントの記録は、何百もあることがある。
        if modified_at(&path).is_none_or(|modified| modified < at - BEFORE) {
            continue;
        }
        let mut parser = parser(harness);
        parser.book().notes = Some(Notes::default());
        read_until_closed(parser.as_mut(), &File::open(&path)?, id, at)?;
        if let Some(contents) = take(parser.as_mut(), id) {
            return Ok(contents);
        }
        parsers.push(parser);
    }
    Ok(timed(parsers, id).unwrap_or_default())
}

/// `id` のやりとりが終わる所まで読む。
fn read_until_closed(
    parser: &mut dyn CallParser,
    file: &File,
    id: &str,
    at: Millis,
) -> io::Result<()> {
    let len = file.metadata()?.len();
    let mut start = start_of(file, len, at - BEFORE)?;
    let limit = start_of(file, len, at + BEFORE)? + STEP;
    // ほかのファイルにあるものを、終わりまで探さない。
    while start < len && (start < limit || parser.book().calls.contains_key(id)) {
        // 1つの応答は、いくつもの行に分かれる。終わった後も、もう1度だけ読む。
        let known = parser.book().calls.get(id);
        let is_last = known.is_some_and(|call| call.ended_at.is_some());
        let end = next_line_start(file, len.min(start + STEP), len)?;
        let read = read_lines(file, start, end, |line| parser.push(line))?;
        if is_last || read == start {
            break;
        }
        start = read;
    }
    Ok(())
}

fn take(parser: &mut dyn CallParser, id: &str) -> Option<Contents> {
    let waiting = parser.waiting();
    let notes = parser.book().notes.as_mut()?;
    if waiting.as_deref() == Some(id) {
        notes.asked(id);
    }
    notes
        .kept
        .remove(id)
        .filter(|one| *one != Contents::default())
}

/// 依頼と、その内容が、別のファイルに分かれているもの。
fn timed(mut parsers: Vec<Box<dyn CallParser>>, id: &str) -> Option<Contents> {
    let mut calls: Vec<Call> = Vec::new();
    for parser in &parsers {
        parser.collect(&mut calls);
    }
    let is_model = |call: &&Call| matches!(call.action, Action::Model(_));
    let times: Vec<_> = (calls.iter().filter(is_model))
        .map(|call| (call.started_at, call.id == id))
        .collect();
    let (asked_at, _) = times.iter().find(|(_, is_own)| *is_own)?;
    let others = times.iter().map(|(at, _)| *at);
    let before = others.clone().filter(|at| at < asked_at).max();
    let after = others.filter(|at| at > asked_at).min();
    let notes = parsers.pop()?.book().notes.take()?;
    let after = after.unwrap_or(Millis::MAX);
    Some(notes.between(before.unwrap_or_default(), *asked_at, after))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn stamp(second: i64) -> String {
        let at = jiff::Timestamp::from_millisecond(second * 1000);
        at.unwrap().to_string()
    }

    /// `(種類, 見出し, 文)`
    fn told(pieces: &[Piece]) -> Vec<(PieceKind, &str, &str)> {
        let told = pieces.iter().map(|piece| {
            let title = piece.title.as_deref().unwrap_or_default();
            (piece.kind, title, piece.text.as_str())
        });
        told.collect()
    }

    struct Talk {
        harness: Harness,
        _dir: tempfile::TempDir,
        log: std::path::PathBuf,
    }

    impl Talk {
        fn new(harness: Harness, files: &[(&str, Vec<Value>)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            for (name, lines) in files {
                let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
                std::fs::write(dir.path().join(name), text).unwrap();
            }
            let log = dir.path().join(files[0].0);
            Self {
                harness,
                _dir: dir,
                log,
            }
        }

        fn read(&self, id: &str, second: i64) -> Contents {
            read_contents(self.harness, &self.log, id, second * 1000).unwrap()
        }
    }

    #[test]
    fn a_claude_request_carries_what_was_added_since_the_last_one() {
        let user = |second, content: Value| json!({"type": "user", "timestamp": stamp(second), "message": {"content": content}});
        let asked = |second, id: &str, thread: &str| {
            json!({"type": "api-request", "timestamp": stamp(second), "id": id, "params": {},
                   "thread": {"type": thread}})
        };
        let reply = |second, id: &str, block: Value| {
            json!({"type": "assistant", "timestamp": stamp(second), "requestId": id,
                   "message": {"content": [block]}})
        };
        let run = json!({"type": "tool_use", "id": "t", "name": "Bash",
                         "input": {"command": "git push --token abc123"}});
        let result = json!([{"type": "tool_result", "tool_use_id": "t", "content": "送った"}]);
        let note = json!({"type": "attachment", "timestamp": stamp(1),
                          "attachment": {"type": "date_change"}, "rendered": [{"content": "翌日"}]});
        let unsent = json!({"type": "attachment", "timestamp": stamp(1),
                            "attachment": {"type": "hook"}});
        let error = json!({"type": "system", "subtype": "api_error", "timestamp": stamp(7),
                           "retryAttempt": 1, "error": {"status": 529}});
        let said = "送って<system-reminder>急ぐ</system-reminder>";
        let lines = vec![
            user(1, json!(said)),
            note,
            unsent,
            asked(2, "a", "create"),
            reply(3, "r1", json!({"type": "thinking", "thinking": "調べる"})),
            reply(4, "r1", json!({"type": "text", "text": "送ります。"})),
            reply(4, "r1", run),
            user(5, result),
            asked(6, "b", "continue"),
            error,
            reply(9, "r2", json!({"type": "text", "text": "終わりました。"})),
            user(10, json!("次は")),
            asked(11, "c", "continue"),
        ];
        let talk = Talk::new(Harness::ClaudeCode, &[("a.jsonl", lines)]);

        let first = talk.read("a", 2);
        assert_eq!(first.is_whole, Some(true));
        let sent = [
            (PieceKind::Added, "system-reminder", "急ぐ"),
            (PieceKind::Prompt, "", "送って"),
            (PieceKind::Added, "date_change", "翌日"),
        ];
        assert_eq!(told(&first.sent), sent);
        let received = [
            (PieceKind::Thinking, "", "調べる"),
            (PieceKind::Reply, "", "送ります。"),
            (PieceKind::Call, "Bash: git push --token ***", ""),
        ];
        assert_eq!(told(&first.received), received);

        let tool = talk.read("t", 4);
        let input = [(PieceKind::Input, "", "command: git push --token ***")];
        assert_eq!(told(&tool.sent), input);
        assert_eq!(told(&tool.received), [(PieceKind::Output, "", "送った")]);

        // やり直した依頼でも、送るものは同じ。
        let result = [(PieceKind::Result, "Bash: git push --token ***", "送った")];
        assert_eq!(told(&talk.read("b", 6).sent), result);
        let retried = talk.read("r2", 9);
        assert_eq!(told(&retried.sent), result);
        assert_eq!(
            told(&retried.received),
            [(PieceKind::Reply, "", "終わりました。")]
        );

        let last = talk.read("c", 11);
        assert_eq!(last.is_whole, Some(false));
        assert_eq!(told(&last.sent), [(PieceKind::Prompt, "", "次は")]);
        assert_eq!(last.received, []);
        assert_eq!(talk.read("unknown", 11), Contents::default());
    }

    #[test]
    fn a_codex_request_is_read_before_and_after_its_answer() {
        let row = |second, kind: &str, payload: Value| json!({"type": kind, "timestamp": stamp(second), "payload": payload});
        let item = |second, payload: Value| row(second, "response_item", payload);
        let done = |second: i64, item: Value| {
            let at = second * 1000;
            row(
                second,
                "event_msg",
                json!({"type": "item_completed", "item": item,
                "started_at_ms": at, "completed_at_ms": at}),
            )
        };
        let usage = json!({"response_id": "r", "usage": {"input_tokens": 1, "output_tokens": 1}});
        let text = |role: &str, text: &str| json!({"type": "message", "role": role, "content": [{"type": "text", "text": text}]});
        let lines = vec![
            item(1, text("user", "調べて")),
            done(1, json!({"type": "UserMessage"})),
            item(2, text("assistant", "動かします。")),
            item(
                2,
                json!({"type": "function_call", "name": "exec", "call_id": "t",
                           "arguments": "{\"cmd\": \"ls\"}"}),
            ),
            row(3, "token_usage_record", usage),
            done(
                4,
                json!({"type": "CommandExecution", "id": "run", "command": ["sh", "-c", "ls"],
                           "aggregated_output": "a.rs"}),
            ),
            item(
                4,
                json!({"type": "function_call_output", "call_id": "t", "output": "a.rs"}),
            ),
        ];
        let talk = Talk::new(Harness::Codex, &[("a.jsonl", lines)]);
        let first = talk.read("request-1000", 1);
        assert_eq!(told(&first.sent), [(PieceKind::Prompt, "", "調べて")]);
        let received = [
            (PieceKind::Reply, "", "動かします。"),
            (PieceKind::Call, "Shell: ls", ""),
        ];
        assert_eq!(told(&first.received), received);
        let run = talk.read("run", 4);
        assert_eq!(told(&run.sent), [(PieceKind::Input, "", "ls")]);
        assert_eq!(told(&run.received), [(PieceKind::Output, "", "a.rs")]);
        // まだ応答を待っている依頼。
        let waiting = talk.read("request-4000", 4);
        assert_eq!(
            told(&waiting.sent),
            [(PieceKind::Result, "Shell: ls", "a.rs")]
        );
        assert_eq!(waiting.received, []);
    }

    #[test]
    fn a_result_of_agy_belongs_to_the_tool_called_in_the_same_order() {
        let step = |index: u64, second, kind: &str, content: &str, tools: Value| {
            json!({"step_index": index, "type": kind, "status": "DONE", "content": content,
                   "created_at": stamp(second), "tool_calls": tools})
        };
        let tools = json!([
            {"name": "view_file", "args": {"AbsolutePath": "\"/w/a\""}},
            {"name": "run_command", "args": {"CommandLine": "\"git push\""}},
        ]);
        let lines = vec![
            step(0, 1, "USER_INPUT", "送って", json!([])),
            step(1, 2, "PLANNER_RESPONSE", "", tools),
            step(2, 3, "VIEW_FILE", "中身", json!([])),
            step(3, 4, "RUN_COMMAND", "送った", json!([])),
        ];
        let talk = Talk::new(Harness::Agy, &[("transcript.jsonl", lines)]);
        let first = talk.read("step-1", 2);
        assert_eq!(told(&first.sent), [(PieceKind::Prompt, "", "送って")]);
        let calls: Vec<_> = told(&first.received)
            .into_iter()
            .map(|(_, title, _)| title)
            .collect();
        assert_eq!(calls, ["view_file: /w/a", "run_command: git push"]);
        assert_eq!(
            told(&talk.read("step-1-1", 4).received),
            [(PieceKind::Output, "", "送った")]
        );
        let waiting = talk.read("step-4", 4);
        let sent = [
            (PieceKind::Result, "view_file: /w/a", "中身"),
            (PieceKind::Result, "run_command: git push", "送った"),
        ];
        assert_eq!(told(&waiting.sent), sent);
    }

    #[test]
    fn a_secret_split_between_chunks_is_hidden() {
        let token = format!("ghp_{}", "a1".repeat(18));
        let texts = [
            ("値は ".to_owned() + &token[..12], token[12..].to_owned()),
            ("実行: curl --token abc".into(), "123xyz です".into()),
            (
                "-----BEGIN PRIVATE KEY-----\nMIIEvQ".into(),
                "IBADANBg\n-----END PRIVATE KEY-----".into(),
            ),
        ];
        for (first, second) in texts {
            let mut notes = Notes::default();
            notes.say_at(1, PieceKind::Reply, &first);
            notes.say_at(1, PieceKind::Reply, &second);
            let found = notes.between(0, 1, 2).received;
            let whole = Piece::new(PieceKind::Reply, None, &format!("{first}{second}"));
            assert_eq!(found, [whole]);
            for part in [&token[12..], "123xyz", "MIIEvQ", "IBADANBg"] {
                assert!(!found[0].text.contains(part), "{}", found[0].text);
            }
        }
        // 分かれ目の空白は残る。
        let mut notes = Notes::default();
        notes.say_at(1, PieceKind::Reply, "all ");
        notes.say_at(1, PieceKind::Reply, "done");
        assert_eq!(notes.between(0, 1, 2).received[0].text, "all done");
    }

    #[test]
    fn a_grok_request_is_joined_by_time() {
        let event = |second, kind: &str| json!({"ts": stamp(second), "type": kind});
        let update = |second: i64, update: Value| {
            json!({"timestamp": second, "params": {
                "update": update, "_meta": {"agentTimestampMs": second * 1000}}})
        };
        let chunk = |second, kind: &str, text: &str| {
            update(
                second,
                json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}}),
            )
        };
        let events = vec![
            event(2, "loop_started"),
            event(4, "tool_started"),
            event(6, "loop_started"),
            event(8, "turn_ended"),
        ];
        let updates = vec![
            chunk(1, "user_message_chunk", "送って"),
            chunk(3, "agent_message_chunk", "送り"),
            chunk(3, "agent_message_chunk", "ます。"),
            update(
                4,
                json!({"sessionUpdate": "tool_call", "toolCallId": "t", "title": "run",
                             "rawInput": {"command": "git push"}}),
            ),
            update(
                5,
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "t",
                             "status": "completed",
                             "content": [{"content": {"type": "text", "text": "送った"}}]}),
            ),
            chunk(7, "agent_message_chunk", "終わりました。"),
        ];
        let files = [("events.jsonl", events), (crate::grok::UPDATES, updates)];
        let talk = Talk::new(Harness::Grok, &files);
        let first = talk.read("loop-2000", 2);
        assert_eq!(told(&first.sent), [(PieceKind::Prompt, "", "送って")]);
        let received = [
            (PieceKind::Reply, "", "送ります。"),
            (PieceKind::Call, "run: git push", ""),
        ];
        assert_eq!(told(&first.received), received);
        let second = talk.read("loop-6000", 6);
        assert_eq!(
            told(&second.sent),
            [(PieceKind::Result, "run: git push", "送った")]
        );
        assert_eq!(
            told(&second.received),
            [(PieceKind::Reply, "", "終わりました。")]
        );
        assert_eq!(
            told(&talk.read("t", 4).received),
            [(PieceKind::Output, "", "送った")]
        );
    }
}
