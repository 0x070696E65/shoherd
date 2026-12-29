//! Grok Build の会話の、`events.jsonl` と `updates.jsonl`
//!
//! 依頼とツールの始まりと終わりは前者、ツールの引数は後者にある。

use serde::Deserialize;
use serde_json::Value;
use shoherd_core::{Action, Call, Failure, Millis, ModelCall, PieceKind};

use super::{Book, CallParser, command, mcp, status_in, web};
use crate::context::{Call as ToolUse, body, readable, title_of};
use crate::grok::tool_detail;
use crate::log::parse_time;

#[derive(Default)]
pub struct Parser {
    book: Book,
    asked: Option<String>,
    /// 断られた時刻と、その状態
    refused: Vec<(Millis, u16)>,
}

#[derive(Deserialize)]
struct Event {
    ts: String,
    #[serde(rename = "type")]
    kind: String,
    outcome: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    timestamp: Millis,
    params: Params,
}

#[derive(Deserialize)]
struct Params {
    update: Update,
    #[serde(default, rename = "_meta")]
    meta: Meta,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Meta {
    agent_timestamp_ms: Option<Millis>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    #[serde(rename = "sessionUpdate")]
    kind: String,
    tool_call_id: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    raw_input: Value,
    #[serde(default)]
    content: Value,
    status: Option<String>,
    #[serde(rename = "type")]
    state: Option<String>,
    message: Option<String>,
}

fn action(name: &str, input: &Value) -> Option<Action> {
    let text = |key: &str| input[key].as_str();
    if let Some(action) = mcp(name) {
        return Some(action);
    }
    if let Some(text) = text("command") {
        return Some(command(text));
    }
    if name.contains("web_search") {
        return Some(web(true, text("query").unwrap_or_default()));
    }
    text("url").map(|url| web(false, url))
}

/// ツールが書いたファイル。前の内容を指定する書き換えでは、新しくはできない。
fn created<'a>(name: &str, input: &'a Value) -> Option<&'a str> {
    let is_edit = |key: &str| input[key].as_str().is_some_and(|text| !text.is_empty());
    let is_new = name.starts_with("write") || name == "search_replace" && !is_edit("old_string");
    input["file_path"].as_str().filter(|_| is_new)
}

impl CallParser for Parser {
    fn push(&mut self, line: &[u8]) {
        if let Ok(event) = serde_json::from_slice::<Event>(line) {
            if let Some(at) = parse_time(&event.ts) {
                self.event(&event, at);
            }
        } else if let Ok(line) = serde_json::from_slice::<Line>(line) {
            let at = line.params.meta.agent_timestamp_ms;
            self.update(line.params.update, at.unwrap_or(line.timestamp * 1000));
        }
    }

    fn collect(&self, calls: &mut Vec<Call>) {
        self.book.collect(calls);
        // 失敗したことは `events.jsonl` に、理由は後で読む `updates.jsonl` にある。
        for (at, status) in &self.refused {
            let before = calls.iter_mut().filter(|call| call.started_at <= *at);
            let failures = before.filter_map(|call| match &mut call.action {
                Action::Model(model) => Some((call.started_at, model.failure.as_mut()?)),
                _ => None,
            });
            if let Some((_, failure)) = failures.max_by_key(|(started_at, _)| *started_at) {
                failure.status = Some(*status);
            }
        }
    }

    fn book(&mut self) -> &mut Book {
        &mut self.book
    }
}

impl Parser {
    fn event(&mut self, event: &Event, at: Millis) {
        let kind = event.kind.as_str();
        // 依頼の応答が終わると、ツールか次の依頼に進む。
        let is_next = [
            "loop_started",
            "tool_started",
            "permission_requested",
            "turn_ended",
        ];
        if is_next.contains(&kind)
            && let Some(asked) = self.asked.take()
        {
            self.book.close(&asked, at);
            if event.outcome.as_deref() == Some("error")
                && let Some(model) = self.book.model(&asked)
            {
                model.failure = Some(Failure::default());
            }
        }
        if kind == "loop_started" {
            let id = format!("loop-{at}");
            self.book.open(&id, at, Action::Model(ModelCall::default()));
            self.asked = Some(id);
        }
    }

    fn update(&mut self, update: Update, at: Millis) {
        if update.kind == "retry_state" && update.state.as_deref() == Some("failed") {
            let status = update.message.as_deref().and_then(status_in);
            // この行の時刻は、秒より下が切り捨てられている。
            self.refused.extend(status.map(|status| (at + 999, status)));
        }
        self.noted(&update, at);
        let Some(id) = update.tool_call_id else {
            return;
        };
        if update.kind == "tool_call"
            && let Some(action) = action(&update.title, &update.raw_input)
        {
            self.book.open(&id, at, action);
        }
        if update.kind == "tool_call"
            && let Some(path) = created(&update.title, &update.raw_input)
        {
            self.book.wrote(&id, at, path);
        }
        if matches!(update.status.as_deref(), Some("completed" | "failed")) {
            self.book.close(&id, at);
        }
    }

    fn noted(&mut self, update: &Update, at: Millis) {
        let Some(notes) = &mut self.book.notes else {
            return;
        };
        let text = update.content["text"].as_str().unwrap_or_default();
        match (update.kind.as_str(), &update.tool_call_id) {
            ("user_message_chunk", _) => notes.say_at(at, PieceKind::Prompt, text),
            ("agent_message_chunk", _) => notes.say_at(at, PieceKind::Reply, text),
            ("agent_thought_chunk", _) => notes.say_at(at, PieceKind::Thinking, text),
            ("tool_call", Some(id)) => {
                let detail = tool_detail(&update.raw_input);
                let call = ToolUse {
                    id: id.clone(),
                    title: title_of(&update.title, detail.as_deref()),
                    input: readable(&update.raw_input),
                };
                notes.call_at(at, &call);
            }
            (_, Some(id)) if matches!(update.status.as_deref(), Some("completed" | "failed")) => {
                let parts = update.content.as_array().into_iter().flatten();
                let parts = parts.map(|part| part["content"].clone()).collect();
                notes.return_at(at, id, &body(&Value::Array(parts)).0);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::parsed;
    use super::*;
    use serde_json::json;
    use shoherd_core::Harness;

    fn event(second: u32, kind: &str) -> String {
        json!({"ts": format!("1970-01-01T00:00:{second:02}Z"), "type": kind}).to_string()
    }

    fn update(second: u32, update: &Value) -> String {
        json!({"timestamp": second, "params": {"update": update}}).to_string()
    }

    #[test]
    fn requests_and_tools_take_turns() {
        let call = json!({
            "sessionUpdate": "tool_call", "toolCallId": "a", "title": "run_terminal_command",
            "rawInput": {"command": "git push"},
        });
        let end = json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "a", "status": "completed",
        });
        let lines = [
            event(1, "turn_started"),
            event(1, "loop_started"),
            event(4, "tool_started"),
            event(6, "loop_started"),
            update(4, &call),
            update(6, &end),
        ];
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        let expected = [
            (1000, Some(4000), Action::Model(ModelCall::default())),
            (4000, Some(6000), command("git push")),
            (6000, None, Action::Model(ModelCall::default())),
        ];
        assert_eq!(parsed(Harness::Grok, &lines), expected);
    }

    #[test]
    fn a_refused_request_has_its_status() {
        let refused = json!({
            "sessionUpdate": "retry_state", "type": "failed", "error_type": "api",
            "message": "API error (status 426 Upgrade Required): version 0.2.3 is outdated.",
        });
        let lines = [
            event(1, "loop_started"),
            json!({"ts": "1970-01-01T00:00:03Z", "type": "turn_ended", "outcome": "error"})
                .to_string(),
            update(2, &refused),
        ];
        let lines: Vec<_> = lines.iter().map(String::as_str).collect();
        let failure = Failure {
            status: Some(426),
            ..Failure::default()
        };
        let call = ModelCall {
            failure: Some(failure),
            ..ModelCall::default()
        };
        let expected = [(1000, Some(3000), Action::Model(call))];
        assert_eq!(parsed(Harness::Grok, &lines), expected);
    }

    #[test]
    fn tools_are_told_from_their_name_and_arguments() {
        let url = json!({"url": "https://example.com/"});
        assert_eq!(
            action("web_fetch", &url),
            Some(web(false, "https://example.com/"))
        );
        let query = json!({"query": "天気"});
        assert_eq!(action("web_search", &query), Some(web(true, "天気")));
        assert_eq!(action("grep", &query), None);
    }
}
