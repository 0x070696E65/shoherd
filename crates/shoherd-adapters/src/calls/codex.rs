//! Codex の会話ログ。
//!
//! 応答が終わると `token_usage_record` ができる。依頼を送った時刻は書かれないので、その前の、指示か
//! ツールの結果が書かれた時刻とみなす。

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;
use shoherd_core::{Action, Call, Failure, Millis, ModelCall, PieceKind};

use super::{Book, CallParser, command, web};
use crate::context::codex::{call, said};
use crate::context::{body, readable};
use crate::log::parse_time;

#[derive(Deserialize)]
struct Line<'a> {
    timestamp: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(borrow)]
    payload: &'a RawValue,
}

#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    response_id: String,
    model: Option<String>,
    usage: Usage,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    output_tokens: u64,
}

#[derive(Deserialize)]
struct Done {
    item: Value,
    started_at_ms: Option<Millis>,
    completed_at_ms: Option<Millis>,
}

#[derive(Default)]
pub struct Parser {
    book: Book,
    /// 応答を待ち始めた時刻
    asked_at: Option<Millis>,
    /// 最後の依頼が失敗したことを、もう読んだか
    has_failed: bool,
    model: Option<String>,
}

impl CallParser for Parser {
    fn push(&mut self, line: &[u8]) {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        let Some(at) = parse_time(&line.timestamp) else {
            return;
        };
        let payload = line.payload.get();
        match line.kind.as_str() {
            "token_usage_record" => {
                if let Ok(answer) = serde_json::from_str::<Answer>(payload) {
                    self.answered(answer, at);
                }
            }
            "turn_context" => {
                let model = serde_json::from_str::<Value>(payload).unwrap_or_default();
                self.model = model["model"].as_str().map(str::to_owned);
            }
            "event_msg" | "response_item" => {
                if line.kind == "response_item" {
                    self.noted_item(payload);
                }
                let kind = serde_json::from_str::<Kind>(payload).ok();
                match kind.and_then(|one| one.kind).as_deref() {
                    Some("task_started" | "custom_tool_call_output" | "function_call_output") => {
                        self.ask(at);
                    }
                    Some("task_complete") => {
                        // すぐに断られると、終わりの行にだけ理由が書かれる。
                        let end = serde_json::from_str::<Value>(payload).unwrap_or_default();
                        if !end["error"].is_null() && !self.has_failed {
                            self.failed(&end["error"].to_string(), at);
                        }
                        self.asked_at = None;
                    }
                    Some("turn_aborted") => self.asked_at = None,
                    Some("error" | "stream_error") => self.failed(payload, at),
                    Some("item_completed") => {
                        if let Ok(done) = serde_json::from_str::<Done>(payload) {
                            self.done(&done, at);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn collect(&self, calls: &mut Vec<Call>) {
        self.book.collect(calls);
        if let Some(started_at) = self.asked_at {
            let action = Action::Model(ModelCall {
                model: self.model.clone(),
                ..ModelCall::default()
            });
            calls.push(Call {
                id: request(started_at),
                started_at,
                ended_at: None,
                action,
            });
        }
    }

    fn book(&mut self) -> &mut Book {
        &mut self.book
    }

    fn waiting(&self) -> Option<String> {
        self.asked_at.map(request)
    }
}

/// 応答が終わる前と後で、同じ依頼だと分かる名前。
fn request(started_at: Millis) -> String {
    format!("request-{started_at}")
}

impl Parser {
    fn ask(&mut self, at: Millis) {
        self.asked_at = Some(at);
        self.has_failed = false;
    }

    fn answered(&mut self, answer: Answer, at: Millis) {
        let started_at = self.asked_at.take().unwrap_or(at);
        let call = ModelCall {
            model: answer.model,
            input: Some(answer.usage.input_tokens),
            cached: Some(answer.usage.cached_input_tokens),
            output: Some(answer.usage.output_tokens),
            request_id: Some(answer.response_id),
            failure: None,
        };
        let id = request(started_at);
        self.book.open(&id, started_at, Action::Model(call));
        self.book.close(&id, at);
    }

    fn failed(&mut self, payload: &str, at: Millis) {
        let Some(started_at) = self.asked_at.take() else {
            return;
        };
        let call = ModelCall {
            model: self.model.clone(),
            failure: Some(Failure {
                status: super::status_in(payload),
                ..Failure::default()
            }),
            ..ModelCall::default()
        };
        let id = request(started_at);
        self.book.open(&id, started_at, Action::Model(call));
        self.book.close(&id, at);
        self.ask(at);
        self.has_failed = true;
    }

    fn done(&mut self, done: &Done, at: Millis) {
        let item = &done.item;
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let action = match item["type"].as_str() {
            Some("UserMessage") => {
                self.ask(at);
                return;
            }
            // シェルに渡す文は、最後の引数に入る。
            Some("CommandExecution") => {
                let args = item["command"].as_array().and_then(|args| args.last());
                command(&args.map(text).unwrap_or_default())
            }
            Some("McpToolCall") => Action::Mcp {
                server: text(&item["server"]),
                tool: text(&item["tool"]),
            },
            Some("Extension") if item["kind"] == "web.search" => {
                match item["action"]["url"].as_str() {
                    Some(url) => web(false, url),
                    None => web(true, &text(&item["query"])),
                }
            }
            _ => return,
        };
        let id = text(&item["id"]);
        let ended_at = done.completed_at_ms.unwrap_or(at);
        let started_at = done.started_at_ms.unwrap_or(ended_at);
        self.book.open(&id, started_at, action);
        self.book.close(&id, ended_at);
        self.noted_tool(&id, item);
    }

    /// 送ったものと、応答の一部。
    fn noted_item(&mut self, payload: &str) {
        let Some(notes) = &mut self.book.notes else {
            return;
        };
        let item = serde_json::from_str::<Value>(payload).unwrap_or_default();
        let asked = self.asked_at.map(request).unwrap_or_default();
        match item["type"].as_str().unwrap_or_default() {
            "message" if item["role"] == "assistant" => {
                notes.replied(&asked, PieceKind::Reply, &body(&item["content"]).0);
            }
            "message" => said(&item).for_each(|one| notes.say(&one)),
            "reasoning" => {
                notes.replied(&asked, PieceKind::Thinking, &body(&item["summary"]).0);
            }
            kind if kind.ends_with("_output") => {
                let id = item["call_id"].as_str().unwrap_or_default();
                notes.returned(id, &body(&item["output"]).0);
            }
            kind if kind.ends_with("_call") => {
                if let Some(call) = call(&item) {
                    notes.called(&asked, &call);
                }
            }
            _ => {}
        }
    }

    /// ツールに渡したものと、返ったもの。
    fn noted_tool(&mut self, id: &str, item: &Value) {
        let Some(notes) = &mut self.book.notes else {
            return;
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        match item["type"].as_str() {
            Some("CommandExecution") => {
                let args = item["command"].as_array().and_then(|args| args.last());
                notes.passed(id, None, &args.map(text).unwrap_or_default());
                notes.gave(id, None, &text(&item["aggregated_output"]));
            }
            Some("McpToolCall") => {
                notes.passed(id, None, &readable(&item["arguments"]));
                notes.gave(id, None, &body(&item["result"]["content"]).0);
            }
            _ => {
                notes.passed(id, None, &readable(&item["action"]));
                for page in item["results"].as_array().into_iter().flatten() {
                    notes.gave(id, page["title"].as_str(), &text(&page["snippet"]));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::parsed;
    use super::*;
    use serde_json::json;
    use shoherd_core::Harness;

    fn line(second: u32, kind: &str, payload: &Value) -> String {
        let at = format!("1970-01-01T00:00:{second:02}Z");
        json!({"timestamp": at, "type": kind, "payload": payload}).to_string()
    }

    fn done(second: u32, item: &Value) -> String {
        let times = (second * 1000 - 500, second * 1000);
        let payload = json!({
            "type": "item_completed", "item": item,
            "started_at_ms": times.0, "completed_at_ms": times.1,
        });
        line(second, "event_msg", &payload)
    }

    fn read(lines: &[String]) -> Vec<(Millis, Option<Millis>, Action)> {
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        parsed(Harness::Codex, &lines)
    }

    #[test]
    fn a_request_starts_when_the_last_result_was_written() {
        let usage = json!({"input_tokens": 90, "cached_input_tokens": 80, "output_tokens": 7});
        let answer = json!({"response_id": "r1", "model": "m1", "usage": usage});
        let run = json!({"type": "CommandExecution", "id": "c1", "command": ["zsh", "-lc", "gh pr list"]});
        let find = json!({"type": "McpToolCall", "id": "c2", "server": "docs", "tool": "find"});
        let search = json!({"type": "Extension", "kind": "web.search", "id": "c3", "query": "天気", "action": {"type": "search"}});
        let lines = [
            line(1, "event_msg", &json!({"type": "task_started"})),
            line(2, "turn_context", &json!({"model": "m1"})),
            done(3, &json!({"type": "UserMessage", "id": "u"})),
            line(6, "token_usage_record", &answer),
            done(8, &run),
            done(9, &find),
            done(10, &search),
            line(
                11,
                "response_item",
                &json!({"type": "custom_tool_call_output"}),
            ),
        ];
        let answered = Action::Model(ModelCall {
            model: Some("m1".into()),
            input: Some(90),
            cached: Some(80),
            output: Some(7),
            request_id: Some("r1".into()),
            failure: None,
        });
        let waiting = Action::Model(ModelCall {
            model: Some("m1".into()),
            ..ModelCall::default()
        });
        let found = Action::Mcp {
            server: "docs".into(),
            tool: "find".into(),
        };
        let expected = [
            (3000, Some(6000), answered),
            (7500, Some(8000), command("gh pr list")),
            (8500, Some(9000), found),
            (9500, Some(10_000), web(true, "天気")),
            (11_000, None, waiting),
        ];
        assert_eq!(read(&lines), expected);

        let mut over = lines.to_vec();
        over.push(line(12, "event_msg", &json!({"type": "turn_aborted"})));
        assert_eq!(read(&over).len(), 4);
    }

    #[test]
    fn a_request_refused_at_once_is_a_failure() {
        let end = |error: Value| json!({"type": "task_complete", "error": error});
        let refused = json!({"message": "The model is not supported.", "codex_error_info": "x"});
        let started = json!({"type": "task_started"});
        let lines = [
            line(1, "event_msg", &started),
            line(3, "event_msg", &end(refused.clone())),
            // 途中の失敗を読んでいれば、終わりの行では数えない。
            line(5, "event_msg", &started),
            line(
                6,
                "event_msg",
                &json!({"type": "error", "message": "status 500"}),
            ),
            line(7, "event_msg", &end(refused)),
            line(8, "event_msg", &started),
            line(9, "event_msg", &end(Value::Null)),
        ];
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        let found = parsed(Harness::Codex, &lines);
        let shown = found.iter().map(|(start, end, action)| {
            let Action::Model(call) = action else {
                panic!("{action:?}")
            };
            let status = call.failure.as_ref().map(|failure| failure.status);
            (*start, *end, status)
        });
        let expected = [
            (1000, Some(3000), Some(None)),
            (5000, Some(6000), Some(Some(500))),
        ];
        assert_eq!(shown.collect::<Vec<_>>(), expected);
    }
}
