//! Codex の会話ログ（rollout）。

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;
use shoherd_core::{
    LimitKind, LogFacts, Millis, PendingTool, ToolCall, Turn, TurnEnd, UsageWindow, first_line,
};

use crate::log::{Parser, parse_time, start_turn};
use crate::process::open_files;

/// 会話ログのファイル名（`rollout-<日時>-<セッション ID>`）が表す会話。圧縮したものも含む。
pub(crate) fn conversation_in(file: &str) -> Option<&str> {
    let stem = file
        .strip_suffix(".jsonl")
        .or_else(|| file.strip_suffix(".jsonl.zst"))?;
    let named = stem.strip_prefix("rollout-")?;
    named.get(named.len().checked_sub(36)?..)
}

/// プロセスが会話ログを開いている会話。
pub(crate) fn conversations_of(pid: u32) -> Vec<String> {
    let files = open_files(pid);
    let names = files.iter().filter_map(|path| path.file_name()?.to_str());
    let open: HashSet<_> = names.filter_map(conversation_in).collect();
    open.into_iter().map(str::to_owned).collect()
}

#[derive(Debug, Default)]
pub struct CodexParser {
    facts: LogFacts,
    has_meta: bool,
    /// 砂場の外で動かすときに、利用者の許可を求める設定か
    asks_user: bool,
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    #[serde(borrow)]
    payload: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Tag {
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Meta {
    id: String,
    cwd: Option<PathBuf>,
    timestamp: Option<String>,
    originator: Option<String>,
    source: Option<Value>,
    thread_source: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    content: Vec<ItemText>,
    status: Option<String>,
    #[serde(default)]
    changes: BTreeMap<PathBuf, serde::de::IgnoredAny>,
    command: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ItemText {
    text: Option<String>,
}

#[derive(Deserialize)]
struct RateWindow {
    used_percent: f64,
    window_minutes: Option<u64>,
    resets_at: Option<Millis>,
}

impl Parser for CodexParser {
    fn facts(&self) -> &LogFacts {
        &self.facts
    }

    fn facts_mut(&mut self) -> &mut LogFacts {
        &mut self.facts
    }

    fn push(&mut self, line: &[u8]) {
        let Ok(Line {
            kind,
            timestamp,
            payload: Some(payload),
        }) = serde_json::from_slice::<Line>(line)
        else {
            return;
        };
        let payload = payload.get();
        let at = timestamp.as_deref().and_then(parse_time);

        match kind.as_str() {
            "session_meta" => self.meta(payload),
            "turn_context" => self.asks_user = asks_user(payload),
            "event_msg" => {
                if let Some(at) = at {
                    self.event(payload, at);
                }
            }
            "response_item" => {
                if let Some(at) = at {
                    self.response_item(payload, at);
                }
            }
            _ => {}
        }
    }
}

impl CodexParser {
    /// 分岐した会話には元の会話の `session_meta` も入る。最初の1つが自分のもの。
    fn meta(&mut self, payload: &str) {
        if self.has_meta {
            return;
        }
        let Ok(meta) = serde_json::from_str::<Meta>(payload) else {
            return;
        };
        self.has_meta = true;
        self.facts.session_id = meta.id;
        self.facts.cwd = meta.cwd;
        self.facts.created_at = meta.timestamp.as_deref().and_then(parse_time);
        self.facts.launcher = meta.originator;
        self.facts.is_subagent = meta.thread_source.as_deref() == Some("subagent")
            || meta
                .source
                .is_some_and(|source| source.get("subagent").is_some());
    }

    fn event(&mut self, payload: &str, at: Millis) {
        let kind = serde_json::from_str::<Tag>(payload)
            .ok()
            .and_then(|tag| tag.kind);
        let Some(kind) = kind else { return };
        // 出力の本文が入る大きな行もあるため、使う種類だけを全部読む。
        if !matches!(
            kind.as_str(),
            "task_started"
                | "task_complete"
                | "turn_aborted"
                | "token_count"
                | "item_completed"
                | "user_message"
                | "agent_message"
        ) {
            return;
        }
        if kind == "item_completed" {
            #[derive(Deserialize)]
            struct Completed {
                item: Item,
            }
            if let Ok(Completed { item }) = serde_json::from_str(payload) {
                self.item(item, at);
            }
            return;
        }
        let Ok(event) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        match kind.as_str() {
            "task_started" => {
                self.facts.last_io = at;
                start_turn(&mut self.facts, Some(at));
            }
            "task_complete" => {
                if let Some(text) = event["last_agent_message"].as_str() {
                    self.facts.last_text = Some(text.to_owned());
                }
                let end = match &event["error"] {
                    Value::Null => TurnEnd::Normal,
                    error => self.failure(error),
                };
                self.facts.last_io = at;
                self.end(at, end);
            }
            "turn_aborted" => self.end(at, TurnEnd::Interrupted),
            "token_count" => self.tokens(&event),
            "user_message" => self.prompt(event["message"].as_str(), at),
            "agent_message" => {
                if let Some(text) = event["message"].as_str() {
                    self.facts.last_text = Some(text.to_owned());
                    self.facts.last_io = at;
                }
            }
            _ => {}
        }
    }

    fn item(&mut self, item: Item, at: Millis) {
        self.facts.last_io = at;
        let text = item.content.iter().find_map(|part| part.text.as_deref());
        match item.kind.as_str() {
            "UserMessage" => self.prompt(text, at),
            "AgentMessage" => {
                if let Some(text) = text {
                    self.facts.last_text = Some(text.to_owned());
                }
            }
            "FileChange" if item.status.as_deref() == Some("completed") => {
                self.facts.edited_files.extend(item.changes.into_keys());
            }
            "CommandExecution" => {
                // `["/bin/zsh", "-lc", "pnpm test"]` の最後が実行したコマンド。
                if let Some(command) = item.command.as_ref().and_then(|command| command.last()) {
                    self.facts.last_tool = Some(ToolCall {
                        name: "Shell".into(),
                        detail: first_line(command).map(str::to_owned),
                    });
                }
            }
            _ => {}
        }
    }

    fn prompt(&mut self, text: Option<&str>, at: Millis) {
        self.facts.last_io = at;
        if self.facts.first_prompt.is_none() {
            self.facts.first_prompt = text.and_then(first_line).map(str::to_owned);
        }
    }

    fn response_item(&mut self, payload: &str, at: Millis) {
        #[derive(Deserialize)]
        struct Call {
            #[serde(rename = "type")]
            kind: String,
            call_id: Option<String>,
            name: Option<String>,
            arguments: Option<String>,
            input: Option<String>,
        }
        let Ok(call) = serde_json::from_str::<Call>(payload) else {
            return;
        };
        let Some(id) = call.call_id else { return };
        match call.kind.as_str() {
            "function_call" | "custom_tool_call" => {
                let name = call.name.unwrap_or_default();
                let body = call.arguments.or(call.input).unwrap_or_default();
                let question = name.starts_with("request_user_input").then(|| {
                    serde_json::from_str::<Value>(&body)
                        .ok()
                        .and_then(|input| {
                            input["questions"][0]["question"]
                                .as_str()
                                .map(str::to_owned)
                        })
                        .unwrap_or_default()
                });
                let needs_approval = self.asks_user && body.contains("require_escalated");
                let call = tool_call(name, &body);
                self.facts.last_tool = Some(call.clone());
                self.facts.last_io = at;
                self.facts.pending.push(PendingTool {
                    id,
                    call,
                    started_at: at,
                    timeout: None,
                    question,
                    needs_approval,
                });
            }
            "function_call_output" | "custom_tool_call_output" => {
                self.facts.last_io = at;
                self.facts.pending.retain(|tool| tool.id != id);
            }
            _ => {}
        }
    }

    fn tokens(&mut self, event: &Value) {
        if let Some(total) = event["info"]["last_token_usage"]["total_tokens"].as_u64() {
            self.facts.context_tokens = Some(total);
        }
        let windows: Vec<_> = ["primary", "secondary"]
            .iter()
            .filter_map(|key| RateWindow::deserialize(&event["rate_limits"][key]).ok())
            .map(|window| UsageWindow {
                minutes: window.window_minutes,
                used_percent: window.used_percent,
                resets_at: window.resets_at.map(|seconds| seconds * 1000),
            })
            .collect();
        if !windows.is_empty() {
            self.facts.usage = windows;
        }
    }

    fn failure(&self, error: &Value) -> TurnEnd {
        let info = &error["codex_error_info"];
        // 詳細付きのエラーは `{"種類": {…}}` の形になる。
        let name = info
            .as_str()
            .or_else(|| info.as_object()?.keys().next().map(String::as_str))
            .unwrap_or_default();
        let (kind, resets_at) = match name {
            "usage_limit_exceeded" => (LimitKind::Usage, self.exhausted_until()),
            "context_window_exceeded" => (LimitKind::Context, None),
            name if name.contains("rate_limit") => (LimitKind::Rate, None),
            _ => return TurnEnd::Failed,
        };
        TurnEnd::Limited { kind, resets_at }
    }

    /// 使い切った枠がすべて戻る時刻。
    fn exhausted_until(&self) -> Option<Millis> {
        self.facts
            .usage
            .iter()
            .filter(|window| window.used_percent >= 100.0)
            .filter_map(|window| window.resets_at)
            .max()
    }

    fn end(&mut self, at: Millis, end: TurnEnd) {
        self.facts.pending.clear();
        let started_at = self.facts.turn.as_ref().and_then(|turn| turn.started_at);
        self.facts.turn = Some(Turn {
            started_at,
            ended: Some((at, end)),
        });
    }
}

/// 許可を求める相手が利用者か。求めずに断る設定と、ほかのモデルに審査させる設定がある。
fn asks_user(payload: &str) -> bool {
    #[derive(Deserialize)]
    struct Context {
        #[serde(default)]
        approval_policy: Value,
        approvals_reviewer: Option<String>,
    }
    let Ok(context) = serde_json::from_str::<Context>(payload) else {
        return false;
    };
    let policy = &context.approval_policy;
    let is_asked = match policy.as_str() {
        Some(name) => name != "never",
        None => policy["granular"]["sandbox_approval"] == true,
    };
    is_asked && context.approvals_reviewer.is_none_or(|name| name == "user")
}

/// `exec` などの入力はコードなので、その中のコマンドを取り出す。
pub(crate) fn tool_call(name: String, body: &str) -> ToolCall {
    let from_json = serde_json::from_str::<Value>(body).ok().and_then(|input| {
        ["cmd", "command", "path", "url", "query"]
            .iter()
            .find_map(|key| input[key].as_str().and_then(first_line))
            .map(str::to_owned)
    });
    if let Some(command) = from_json.or_else(|| command_in_code(body)) {
        return ToolCall {
            name: if name == "exec" { "Shell".into() } else { name },
            detail: Some(command),
        };
    }
    ToolCall { name, detail: None }
}

fn command_in_code(code: &str) -> Option<String> {
    let after = &code[code.find("cmd")? + 3..];
    let value = after
        .trim_start_matches(['"', '\''])
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    let quote = value
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let mut out = String::new();
    let mut chars = value[1..].chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next()? {
                'n' => break,
                other => out.push(other),
            },
            '\n' => break,
            ch if ch == quote => break,
            ch => out.push(ch),
        }
    }
    first_line(&out).map(str::to_owned)
}

/// `session_index.jsonl` の1行から、スレッドの ID と名前を取り出す。
pub fn thread_name(line: &[u8]) -> Option<(String, String)> {
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        thread_name: String,
    }
    let entry: Entry = serde_json::from_slice(line).ok()?;
    (!entry.thread_name.trim().is_empty()).then_some((entry.id, entry.thread_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use serde_json::json;

    fn time(second: u32) -> String {
        format!("2026-12-24T01:00:{second:02}.000Z")
    }

    fn ms(second: u32) -> Millis {
        parse_time(&time(second)).unwrap()
    }

    fn line(at: u32, kind: &str, payload: Value) -> Value {
        json!({"timestamp": time(at), "type": kind, "payload": payload})
    }

    fn event(at: u32, payload: Value) -> Value {
        line(at, "event_msg", payload)
    }

    fn item(at: u32, item: Value) -> Value {
        event(at, json!({"type": "item_completed", "item": item}))
    }

    fn meta() -> Value {
        line(
            0,
            "session_meta",
            json!({"id": "c1", "cwd": "/w/api", "originator": "codex-tui",
            "source": "cli", "thread_source": "user"}),
        )
    }

    fn started() -> Value {
        event(1, json!({"type": "task_started", "turn_id": "t"}))
    }

    fn parse(lines: &[Value]) -> LogFacts {
        let mut parser = CodexParser::default();
        for line in lines {
            parser.push(line.to_string().as_bytes());
        }
        parser.facts
    }

    #[test]
    fn a_call_out_of_the_sandbox_needs_the_user_only_when_the_settings_ask() {
        let needs = |policy: Value, reviewer: &str, code: &str| {
            let context = json!({"approval_policy": policy, "approvals_reviewer": reviewer});
            let call = json!({"type": "custom_tool_call", "call_id": "x", "name": "exec",
                "input": code});
            let facts = parse(&[
                meta(),
                started(),
                line(1, "turn_context", context),
                line(2, "response_item", call),
            ]);
            facts.pending[0].needs_approval
        };
        let out = r#"tools.exec_command({"cmd":"ls","sandbox_permissions":"require_escalated"})"#;
        assert!(needs(json!("on-request"), "user", out));
        assert!(needs(
            json!({"granular": {"sandbox_approval": true}}),
            "user",
            out
        ));
        assert!(!needs(
            json!({"granular": {"sandbox_approval": false}}),
            "user",
            out
        ));
        assert!(!needs(json!("never"), "user", out));
        assert!(!needs(json!("on-request"), "auto_review", out));
        assert!(!needs(
            json!("on-request"),
            "user",
            r#"tools.exec_command({"cmd":"ls"})"#
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_conversation_is_known_by_the_log_its_process_keeps_open() {
        const ID: &str = "01a2b2c3-0000-7000-8000-36e06b02acfc";
        let name = format!("rollout-2026-12-26T23-31-24-{ID}");
        assert_eq!(conversation_in(&format!("{name}.jsonl.zst")), Some(ID));
        assert_eq!(conversation_in(&format!("{name}.txt")), None);
        assert_eq!(conversation_in("rollout-a.jsonl"), None);

        let dir = tempfile::tempdir().unwrap();
        let file = std::fs::File::create(dir.path().join(name + ".jsonl")).unwrap();
        // 同じプロセスで同時に動く、ほかのテストのログも見つかることがある。
        let is_open = || conversations_of(std::process::id()).contains(&ID.to_owned());
        assert!(is_open());
        drop(file);
        assert!(!is_open());
    }

    #[test]
    fn a_turn_runs_from_started_to_complete() {
        let mut lines = vec![
            meta(),
            started(),
            item(
                1,
                json!({"type": "UserMessage", "content": [{"type": "text", "text": "一覧の API を直して"}]}),
            ),
            line(
                2,
                "response_item",
                json!({"type": "custom_tool_call", "call_id": "x", "name": "exec",
                "input": "const r = await tools.exec_command({cmd: \"pnpm test\\nls\", yield: 1})"}),
            ),
        ];
        let facts = parse(&lines);
        assert_eq!(facts.session_id, "c1");
        assert_eq!(facts.first_prompt.as_deref(), Some("一覧の API を直して"));
        assert_eq!(facts.pending.len(), 1);
        assert_eq!(
            facts.last_tool,
            Some(ToolCall {
                name: "Shell".into(),
                detail: Some("pnpm test".into())
            })
        );

        lines.extend([
            line(3, "response_item", json!({"type": "custom_tool_call_output", "call_id": "x", "output": "ok"})),
            item(4, json!({"type": "FileChange", "status": "completed",
                "changes": {"/w/api/a.ts": {"type": "update", "unified_diff": "…"}}})),
            item(4, json!({"type": "FileChange", "status": "failed", "changes": {"/w/api/b.ts": {"type": "add"}}})),
            event(5, json!({"type": "token_count", "info": {"last_token_usage": {"total_tokens": 4200}},
                "rate_limits": {"primary": {"used_percent": 32.0, "window_minutes": 300, "resets_at": 1766600000}, "secondary": null}})),
            event(6, json!({"type": "task_complete", "last_agent_message": "直しました。"})),
        ]);
        let facts = parse(&lines);
        assert!(facts.pending.is_empty());
        assert_eq!(
            facts.edited_files.iter().collect::<Vec<_>>(),
            [Path::new("/w/api/a.ts")]
        );
        assert_eq!(facts.context_tokens, Some(4200));
        assert_eq!(facts.usage.len(), 1);
        assert_eq!(facts.usage[0].resets_at, Some(1_766_600_000_000));
        assert_eq!(
            facts.turn,
            Some(Turn {
                started_at: Some(ms(1)),
                ended: Some((ms(6), TurnEnd::Normal))
            })
        );
    }

    #[test]
    fn endings_other_than_success_are_told_apart() {
        let complete = |info: Value| {
            event(
                6,
                json!({"type": "task_complete", "error": {"message": "…", "codex_error_info": info}}),
            )
        };
        let limits = event(
            5,
            json!({"type": "token_count", "rate_limits": {
            "primary": {"used_percent": 100.0, "window_minutes": 300, "resets_at": 1766600000},
            "secondary": {"used_percent": 40.0, "window_minutes": 10080, "resets_at": 1766900000}}}),
        );
        let cases = [
            (
                complete(json!("usage_limit_exceeded")),
                TurnEnd::Limited {
                    kind: LimitKind::Usage,
                    resets_at: Some(1_766_600_000_000),
                },
            ),
            (
                complete(json!("context_window_exceeded")),
                TurnEnd::Limited {
                    kind: LimitKind::Context,
                    resets_at: None,
                },
            ),
            (
                complete(json!({"http_connection_failed": {}})),
                TurnEnd::Failed,
            ),
            (
                event(6, json!({"type": "turn_aborted", "reason": "interrupted"})),
                TurnEnd::Interrupted,
            ),
        ];
        for (last, expected) in cases {
            let facts = parse(&[meta(), started(), limits.clone(), last]);
            assert_eq!(facts.turn.unwrap().ended.unwrap().1, expected);
        }
    }

    #[test]
    fn subagents_are_marked_and_only_the_first_meta_counts() {
        let mut child = meta();
        child["payload"]["thread_source"] = json!("subagent");
        assert!(parse(&[child]).is_subagent);

        let mut other = meta();
        other["payload"]["id"] = json!("other");
        assert_eq!(parse(&[meta(), other]).session_id, "c1");
    }

    #[test]
    fn code_without_a_command_shows_only_the_tool_name() {
        assert_eq!(tool_call("js".into(), "{\"code\":\"x\"}").detail, None);
        assert_eq!(tool_call("wait".into(), "").detail, None);
    }
}
