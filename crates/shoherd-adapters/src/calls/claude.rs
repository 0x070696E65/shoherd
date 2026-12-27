//! Claude Code の会話ログ。
//!
//! 依頼を送ると `api-request`、ツールを動かし始めると `call-started` の行ができる。古い版にはどちらも
//! ないので、そのときは前後の行の時刻で代える。

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;
use serde_json::value::RawValue;
use shoherd_core::{Action, Call, Failure, Millis, ModelCall, PieceKind};

use super::{Book, CallParser, command, mcp, status_in, web};
use crate::claude::Usage;
use crate::context::claude::{call, rendered_text, said};
use crate::context::{Said, body};
use crate::log::parse_time;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: String,
    subtype: Option<String>,
    id: Option<String>,
    timestamp: Option<String>,
    request_id: Option<String>,
    forked_from: Option<IgnoredAny>,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_compact_summary: bool,
    #[serde(default)]
    is_api_error_message: bool,
    api_error_status: Option<Value>,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    thread: Option<&'a RawValue>,
    #[serde(borrow)]
    error: Option<&'a RawValue>,
    #[serde(borrow)]
    tool_use_result: Option<&'a RawValue>,
    /// 指示に足した文と、その送ったときの形
    #[serde(borrow)]
    attachment: Option<&'a RawValue>,
    #[serde(borrow)]
    rendered: Option<&'a RawValue>,
    retry_attempt: Option<u32>,
    retry_in_ms: Option<f64>,
    tool_use_id: Option<String>,
    name: Option<String>,
    #[serde(borrow)]
    input: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Params {
    model: Option<String>,
}

/// サーバーに残っている会話の、続きとして送ったか。
#[derive(Deserialize)]
struct Thread {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Message {
    model: Option<String>,
    usage: Option<Usage>,
    #[serde(default)]
    content: Value,
}

#[derive(Deserialize)]
struct Reason {
    #[serde(default)]
    message: String,
    status: Option<u16>,
    connection: Option<Connection>,
}

#[derive(Deserialize)]
struct Connection {
    code: Option<String>,
}

#[derive(Deserialize)]
struct Attachment {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    prompt: Value,
}

#[derive(Deserialize)]
struct Fetched {
    code: Option<u16>,
}

#[derive(Default)]
pub struct Parser {
    book: Book,
    /// 応答がまだ1つも届いていない依頼
    asked: Option<String>,
    /// 応答が届いている依頼と、応答の名前
    answering: Option<(String, String)>,
    /// `api-request` がない依頼の、始まりとみなす時刻
    prompted_at: Option<Millis>,
}

fn parse<'a, T: Deserialize<'a>>(raw: Option<&'a RawValue>) -> Option<T> {
    serde_json::from_str(raw?.get()).ok()
}

fn action(name: &str, input: &Value) -> Option<Action> {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    match name {
        "Bash" | "PowerShell" | "Monitor" => Some(command(text("command"))),
        "WebSearch" => Some(web(true, text("query"))),
        "WebFetch" => Some(web(false, text("url"))),
        _ => mcp(name),
    }
}

impl CallParser for Parser {
    fn push(&mut self, line: &[u8]) {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        let at = line.timestamp.as_deref().and_then(parse_time);
        // 分岐したときに、元の会話から写された行。
        let Some(at) = at.filter(|_| line.forked_from.is_none()) else {
            return;
        };
        match line.kind.as_str() {
            "api-request" => self.asked(&line, at),
            "assistant" if line.is_api_error_message => {
                let status = line.api_error_status.as_ref().and_then(Value::as_u64);
                let status = status.and_then(|status| u16::try_from(status).ok());
                let reason = || status_in(line.message.map(RawValue::get).unwrap_or_default());
                if self.asked.is_some() {
                    let status = status.or_else(reason);
                    self.failed(
                        at,
                        Failure {
                            status,
                            ..Failure::default()
                        },
                    );
                }
            }
            "assistant" => self.answered(&line, at),
            "call-started" => {
                let input = parse::<Value>(line.input).unwrap_or_default();
                let action = line.name.and_then(|name| action(&name, &input));
                if let Some((id, action)) = line.tool_use_id.zip(action) {
                    self.book.open(&id, at, action);
                }
            }
            "user" => self.returned(&line, at),
            "attachment" => self.attached(&line),
            "system" if line.subtype.as_deref() == Some("api_error") => self.refused(&line, at),
            _ => {}
        }
    }

    fn collect(&self, calls: &mut Vec<Call>) {
        self.book.collect(calls);
    }

    fn book(&mut self) -> &mut Book {
        &mut self.book
    }
}

impl Parser {
    fn asked(&mut self, line: &Line, at: Millis) {
        let Some(id) = &line.id else { return };
        // 応答を待たずに次を送ったなら、前のものは途中でやめている。
        if let Some(asked) = self.asked.take() {
            self.book.close(&asked, at);
        }
        let model = parse::<Params>(line.params).and_then(|params| params.model);
        self.ask(id, at, model);
        if let Some(notes) = &mut self.book.notes
            && let Some(thread) = parse::<Thread>(line.thread)
        {
            notes.sent_whole(id, thread.kind == "create");
        }
    }

    fn ask(&mut self, id: &str, at: Millis, model: Option<String>) {
        let call = ModelCall {
            model,
            ..ModelCall::default()
        };
        self.book.open(id, at, Action::Model(call));
        self.asked = Some(id.to_owned());
    }

    /// `api-request` がなければ、`name` の依頼があったことにする。
    fn asked_or(&mut self, name: &str, at: Millis) -> String {
        if self.asked.is_none() {
            let started_at = self.prompted_at.take().unwrap_or(at);
            self.ask(name, started_at, None);
        }
        self.asked.take().unwrap_or_default()
    }

    fn answered(&mut self, line: &Line, at: Millis) {
        let Some(message) = parse::<Message>(line.message) else {
            return;
        };
        if let Some(reply) = &line.request_id {
            // 1つの応答は、いくつもの行に分かれる。
            let id = match self.answering.take() {
                Some((id, known)) if known == *reply => id,
                _ => self.asked_or(reply, at),
            };
            self.book.close(&id, at);
            if let Some(call) = self.book.model(&id) {
                call.request_id = Some(reply.clone());
                call.model = message.model.or(call.model.take());
                if let Some(usage) = &message.usage {
                    call.input = Some(usage.context());
                    call.cached = Some(usage.cache_read_input_tokens);
                    call.output = Some(usage.output_tokens);
                }
            }
            self.noted_reply(&id, &message.content);
            self.answering = Some((id, reply.clone()));
        }
        for block in message.content.as_array().into_iter().flatten() {
            if let Some(notes) = &mut self.book.notes {
                call(block).iter().for_each(|call| notes.used(call));
            }
            let name = block["name"].as_str().unwrap_or_default();
            if block["type"] == "tool_use"
                && let Some(id) = block["id"]
                    .as_str()
                    .filter(|id| !self.book.calls.contains_key(*id))
                && let Some(action) = action(name, &block["input"])
            {
                self.book.open(id, at, action);
            }
        }
    }

    fn returned(&mut self, line: &Line, at: Millis) {
        let content = parse::<Message>(line.message).map(|message| message.content);
        let content = content.unwrap_or_default();
        self.noted_words(line, &content);
        let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
        for block in blocks {
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            self.book.close(id, at);
            if let Some(status) = parse::<Fetched>(line.tool_use_result).and_then(|one| one.code) {
                self.book.set_status(id, status);
            }
        }
        let is_stop = |text: &Value| {
            let text = text.as_str().unwrap_or_default();
            text.starts_with("[Request interrupted")
        };
        if (is_stop(&content) || blocks.iter().any(|block| is_stop(&block["text"])))
            && let Some(asked) = self.asked.take()
        {
            self.book.close(&asked, at);
        }
        self.prompted_at = Some(at);
    }

    fn noted_reply(&mut self, id: &str, content: &Value) {
        let Some(notes) = &mut self.book.notes else {
            return;
        };
        for block in content.as_array().into_iter().flatten() {
            let text = |key: &str| block[key].as_str().unwrap_or_default();
            match text("type") {
                "text" => notes.replied(id, PieceKind::Reply, text("text")),
                "thinking" => notes.replied(id, PieceKind::Thinking, text("thinking")),
                _ => {
                    if let Some(call) = call(block) {
                        notes.called(id, &call);
                    }
                }
            }
        }
    }

    /// 次の依頼で送る、指示とツールの結果。
    fn noted_words(&mut self, line: &Line, content: &Value) {
        let Some(notes) = &mut self.book.notes else {
            return;
        };
        let is_added = line.is_meta || line.is_compact_summary;
        let mut say = |text: &str| {
            for one in said(text, is_added) {
                notes.say(&one);
            }
        };
        let Value::Array(blocks) = content else {
            return say(content.as_str().unwrap_or_default());
        };
        for block in blocks {
            if let Some(text) = block["text"].as_str() {
                say(text);
            }
        }
        for block in blocks {
            if let Some(id) = block["tool_use_id"].as_str() {
                notes.returned(id, &body(&block["content"]).0);
            }
        }
    }

    fn attached(&mut self, line: &Line) {
        // 送ったときの形がないものは、送られていない。
        if let Some(notes) = &mut self.book.notes
            && let Some(attachment) = parse::<Attachment>(line.attachment)
            && let Some(rendered) = parse::<Value>(line.rendered)
        {
            let (prompt, _) = body(&attachment.prompt);
            // 処理中に送った指示も、ここに記録される。
            notes.say(&if prompt.is_empty() {
                Said::added(Some(&attachment.kind), &rendered_text(&rendered))
            } else {
                Said::own(&prompt)
            });
        }
    }

    /// 応答をもらえず、少し待って同じ依頼をやり直す。やり直しには `api-request` ができない。
    fn refused(&mut self, line: &Line, at: Millis) {
        let attempt = line.retry_attempt;
        let id = format!("error-{at}-{}", attempt.unwrap_or_default());
        let id = self.asked_or(&id, at);
        self.asked = Some(id);
        let reason = parse::<Reason>(line.error);
        let failure = Failure {
            status: reason
                .as_ref()
                .and_then(|reason| reason.status.or_else(|| status_in(&reason.message))),
            code: reason.and_then(|reason| reason.connection?.code),
            attempt,
        };
        self.failed(at, failure);
        let wait = line.retry_in_ms.unwrap_or_default();
        self.prompted_at = Some(at + wait as Millis);
    }

    fn failed(&mut self, at: Millis, failure: Failure) {
        let Some(id) = self.asked.take() else { return };
        self.book.close(&id, at);
        if let Some(call) = self.book.model(&id) {
            call.failure = Some(failure);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::parsed;
    use super::*;
    use shoherd_core::Harness;

    fn at(second: u32) -> String {
        format!("\"timestamp\":\"1970-01-01T00:00:{second:02}Z\"")
    }

    fn asked(second: u32, id: &str) -> String {
        format!(
            "{{\"type\":\"api-request\",\"id\":\"{id}\",{},\"params\":{{\"model\":\"m1\"}}}}",
            at(second)
        )
    }

    fn reply(second: u32, id: &str, output: u64, block: &str) -> String {
        format!(
            "{{\"type\":\"assistant\",{},\"requestId\":\"{id}\",\"message\":{{\"model\":\"m1\",\"usage\":{{\"input_tokens\":3,\"cache_read_input_tokens\":100,\"output_tokens\":{output}}},\"content\":[{block}]}}}}",
            at(second)
        )
    }

    fn result(second: u32, id: &str, more: &str) -> String {
        format!(
            "{{\"type\":\"user\",{},\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"{id}\"}}]}}{more}}}",
            at(second)
        )
    }

    fn model(id: &str, output: u64) -> Action {
        Action::Model(ModelCall {
            model: Some("m1".into()),
            input: Some(103),
            cached: Some(100),
            output: Some(output),
            request_id: Some(id.into()),
            failure: None,
        })
    }

    fn read(lines: &[String]) -> Vec<(Millis, Option<Millis>, Action)> {
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        parsed(Harness::ClaudeCode, &lines)
    }

    #[test]
    fn a_request_ends_with_the_last_part_of_its_reply() {
        let tool = r#"{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"git push"}}"#;
        let started = format!(
            "{{\"type\":\"call-started\",{},\"toolUseId\":\"t1\",\"name\":\"Bash\",\"input\":{{\"command\":\"git push\"}}}}",
            at(6)
        );
        let lines = [
            asked(1, "a"),
            reply(3, "r1", 5, ""),
            reply(5, "r1", 9, tool),
            started,
            result(8, "t1", ""),
            asked(9, "b"),
        ];
        let expected = [
            (1000, Some(5000), model("r1", 9)),
            (6000, Some(8000), command("git push")),
            (
                9000,
                None,
                Action::Model(ModelCall {
                    model: Some("m1".into()),
                    ..ModelCall::default()
                }),
            ),
        ];
        assert_eq!(read(&lines), expected);
    }

    #[test]
    fn older_logs_use_the_time_of_the_line_before() {
        let tool = r#"{"type":"tool_use","id":"t1","name":"WebFetch","input":{"url":"https://example.com/a"}}"#;
        let lines = [
            result(1, "none", ""),
            reply(4, "r1", 5, tool),
            result(6, "t1", ",\"toolUseResult\":{\"code\":404,\"bytes\":10}"),
            reply(9, "r2", 7, ""),
        ];
        let page = Action::Web {
            search: false,
            target: "https://example.com/a".into(),
            status: Some(404),
        };
        let expected = [
            (1000, Some(4000), model("r1", 5)),
            (4000, Some(6000), page),
            (6000, Some(9000), model("r2", 7)),
        ];
        assert_eq!(read(&lines), expected);
    }

    #[test]
    fn every_failed_attempt_is_kept() {
        let error = |second, attempt, message: &str| {
            format!(
                "{{\"type\":\"system\",\"subtype\":\"api_error\",{},\"retryAttempt\":{attempt},\"retryInMs\":2000.5,\"error\":{{\"message\":\"{message}\",\"connection\":{{\"code\":\"ENOTFOUND\"}}}}}}",
                at(second)
            )
        };
        let lines = [
            asked(1, "a"),
            error(2, 1, "529 busy"),
            error(6, 2, "down"),
            reply(12, "r1", 5, ""),
        ];
        let failed = |model: Option<&str>, status, attempt| {
            Action::Model(ModelCall {
                model: model.map(str::to_owned),
                failure: Some(Failure {
                    status,
                    code: Some("ENOTFOUND".into()),
                    attempt: Some(attempt),
                }),
                ..ModelCall::default()
            })
        };
        let expected = [
            (1000, Some(2000), failed(Some("m1"), Some(529), 1)),
            (4000, Some(6000), failed(None, None, 2)),
            (8000, Some(12_000), model("r1", 5)),
        ];
        assert_eq!(read(&lines), expected);
    }

    #[test]
    fn an_interrupted_request_is_over() {
        let stop = format!(
            "{{\"type\":\"user\",{},\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"[Request interrupted by user]\"}}]}}}}",
            at(4)
        );
        assert_eq!(read(&[asked(1, "a"), stop])[0].1, Some(4000));
        assert_eq!(read(&[asked(1, "a"), asked(3, "b")])[0].1, Some(3000));
    }

    #[test]
    fn lines_copied_from_another_conversation_are_skipped() {
        let copied =
            reply(3, "r1", 5, "").replacen('{', "{\"forkedFrom\":{\"sessionId\":\"x\"},", 1);
        assert_eq!(read(&[copied]), []);
    }

    #[test]
    fn servers_and_tools_are_told_from_the_name() {
        let expected = Action::Mcp {
            server: "plugin_docs_docs".into(),
            tool: "query-docs".into(),
        };
        assert_eq!(
            action("mcp__plugin_docs_docs__query-docs", &Value::Null),
            Some(expected)
        );
        assert_eq!(action("Read", &Value::Null), None);
    }
}
