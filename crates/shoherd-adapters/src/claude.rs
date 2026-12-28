//! Claude Code の会話ログ。

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;
use serde_json::value::RawValue;
use shoherd_core::{
    Activity, LimitKind, LogFacts, Millis, PendingTool, ToolCall, Turn, TurnEnd, first_line,
};

use crate::log::{Parser, parse_time, relative_to, start_turn};

/// Claude Code が動いている間だけ残す `sessions/<pid>.json` の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeProcess {
    pub pid: u32,
    pub session_id: String,
    pub started_at: Millis,
    /// `status` が表すこと。書かれていないか、知らない値なら `None`
    pub activity: Option<Activity>,
}

/// 実行中の Claude Code の一覧。フォルダを読めなければエラーを返す。
pub fn claude_processes(claude_home: &Path) -> io::Result<Vec<ClaudeProcess>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Record {
        pid: u32,
        session_id: String,
        started_at: Millis,
        status: Option<String>,
        waiting_for: Option<String>,
        status_updated_at: Option<Millis>,
    }

    let mut processes = Vec::new();
    for entry in fs::read_dir(claude_home.join("sessions"))? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        // 書き換えの途中や、一覧をとった後に消えた記録は飛ばす。
        let record = fs::read(&path)
            .ok()
            .and_then(|text| serde_json::from_slice::<Record>(&text).ok());
        if let Some(record) = record {
            processes.push(ClaudeProcess {
                pid: record.pid,
                session_id: record.session_id,
                started_at: record.started_at,
                activity: match record.status.as_deref() {
                    Some("busy") => Some(Activity::Busy),
                    Some("idle") => Some(Activity::Idle),
                    // 利用者が設定などの画面を開いただけのときも `waiting` になる。
                    Some("waiting") if record.waiting_for.as_deref() != Some("dialog open") => {
                        Some(Activity::Asking {
                            since: record.status_updated_at,
                        })
                    }
                    _ => None,
                },
            });
        }
    }
    Ok(processes)
}

#[derive(Debug, Default)]
pub struct ClaudeParser {
    facts: LogFacts,
    custom_title: bool,
    /// 処理を終えた応答の ID。同じ応答の続きの行で、処理を再開したとみなさないために使う
    ended_message: Option<String>,
    /// 処理が終わった後に、フックなどが書いた時刻。応答が続けば、ここから再開したことになる
    resumed_at: Option<Millis>,
    /// 読んでいる行が、分岐したときに元の会話から写されたものか
    is_copied: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: String,
    forked_from: Option<IgnoredAny>,
    timestamp: Option<String>,
    session_id: Option<String>,
    cwd: Option<PathBuf>,
    entrypoint: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_compact_summary: bool,
    #[serde(default)]
    is_api_error_message: bool,
    #[serde(default)]
    interrupted_by_cancel: bool,
    #[serde(borrow)]
    error: Option<&'a RawValue>,
    message: Option<Message>,
    #[serde(borrow)]
    tool_use_result: Option<&'a RawValue>,
    attachment: Option<Attachment>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    stop_reason: Option<String>,
    usage: Option<Usage>,
    content: Option<Content>,
}

#[derive(Deserialize)]
pub(crate) struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

impl Usage {
    /// 送った内容の全体。
    pub(crate) fn context(&self) -> u64 {
        self.input_tokens + self.cache_read_input_tokens + self.cache_creation_input_tokens
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
    id: Option<String>,
    name: Option<String>,
    input: Option<Value>,
    tool_use_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolResult {
    file_path: Option<PathBuf>,
    status: Option<String>,
    agent_id: Option<String>,
}

#[derive(Deserialize)]
struct Attachment {
    #[serde(rename = "type")]
    kind: Option<String>,
    prompt: Option<Value>,
}

impl Parser for ClaudeParser {
    fn facts(&self) -> &LogFacts {
        &self.facts
    }

    fn facts_mut(&mut self) -> &mut LogFacts {
        &mut self.facts
    }

    fn push(&mut self, line: &[u8]) {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        if line.is_sidechain {
            return;
        }
        self.is_copied = line.forked_from.is_some();

        let facts = &mut self.facts;
        if facts.session_id.is_empty()
            && let Some(id) = &line.session_id
        {
            facts.session_id.clone_from(id);
        }
        if facts.cwd.is_none() {
            facts.cwd.clone_from(&line.cwd);
        }
        if facts.launcher.is_none() {
            facts.launcher.clone_from(&line.entrypoint);
        }

        let at = line.timestamp.as_deref().and_then(parse_time);
        match line.kind.as_str() {
            "custom-title" => {
                if let Some(title) = line.custom_title.filter(|title| !title.is_empty()) {
                    self.facts.title = Some(title);
                    self.custom_title = true;
                }
            }
            "ai-title" if !self.custom_title => {
                self.facts.title = line.ai_title.or(self.facts.title.take());
            }
            "user" => self.user(line, at),
            "assistant" => self.assistant(line, at),
            "attachment" => self.attachment(line, at),
            _ => {}
        }
    }
}

impl ClaudeParser {
    fn user(&mut self, line: Line, at: Option<Millis>) {
        let Some(at) = at else { return };
        if line.is_compact_summary {
            return;
        }

        if let Some(result) = line
            .tool_use_result
            .and_then(|raw| serde_json::from_str::<ToolResult>(raw.get()).ok())
        {
            if let Some(path) = result.file_path {
                self.facts.edited_files.insert(path);
            }
            if result.status.as_deref() == Some("async_launched")
                && let Some(id) = result.agent_id
            {
                self.facts.background_agents.insert(id, at);
            }
        }

        let mut text = String::new();
        match line.message.and_then(|message| message.content) {
            Some(Content::Text(body)) => text = body,
            Some(Content::Blocks(blocks)) => {
                for block in blocks {
                    match block.kind.as_str() {
                        "tool_result" => {
                            self.facts.last_io = at;
                            self.facts
                                .pending
                                .retain(|tool| Some(&tool.id) != block.tool_use_id.as_ref());
                        }
                        // 画像だけの指示でも、処理の開始として扱う。
                        "text" | "image" | "document" => {
                            text.push_str(block.text.as_deref().unwrap_or(" "));
                            text.push('\n');
                        }
                        _ => {}
                    }
                }
            }
            None => {}
        }

        if line.interrupted_by_cancel || text.starts_with("[Request interrupted by user") {
            self.end(at, TurnEnd::Interrupted);
            return;
        }
        if text.is_empty() {
            return;
        }
        if finish_background_agents(&mut self.facts, &text) {
            self.facts.last_io = at;
            if self.is_ended() {
                self.start(at);
            }
            return;
        }
        // スラッシュコマンドなどは応答を伴わないことがある。応答が来たときに処理の開始とみなす。
        let is_command = ["<command-", "<local-command-", "<bash-"]
            .iter()
            .any(|tag| text.starts_with(tag));
        if line.is_meta || is_command {
            self.resumed_at.get_or_insert(at);
            return;
        }

        self.facts.last_io = at;
        if self.facts.first_prompt.is_none() {
            self.facts.first_prompt = Some(first_line(&text).unwrap_or_default().to_owned());
        }
        self.start(at);
    }

    fn assistant(&mut self, line: Line, at: Option<Millis>) {
        let (Some(at), Some(message)) = (at, line.message) else {
            return;
        };

        if line.is_api_error_message {
            let text = message.content.as_ref().map(first_text).unwrap_or_default();
            self.end(at, api_error(line.error.map(RawValue::get), &text));
            return;
        }
        if message.model.as_deref() == Some("<synthetic>") {
            // 停止操作の直後に書かれる無応答の行では、終わり方を変えない。
            if !self.is_ended() {
                self.end(at, TurnEnd::Failed);
            }
            return;
        }

        let continues = message.id.is_some() && message.id == self.ended_message;
        if self.facts.turn.is_none() || (self.is_ended() && !continues) {
            self.start(self.resumed_at.unwrap_or(at));
        }
        self.facts.last_io = at;

        if let Some(usage) = &message.usage {
            self.facts.context_tokens = Some(usage.context());
        }
        match message.content {
            Some(Content::Text(text)) => self.facts.last_text = Some(text),
            Some(Content::Blocks(blocks)) => {
                for block in blocks {
                    match block.kind.as_str() {
                        "text" => {
                            self.facts.last_text =
                                block.text.filter(|text| !text.trim().is_empty());
                        }
                        "tool_use" => self.tool_use(block, at),
                        _ => {}
                    }
                }
            }
            None => {}
        }

        // `tool_use` と `max_tokens` のあとは処理が続く。
        if matches!(
            message.stop_reason.as_deref(),
            Some("end_turn" | "stop_sequence" | "refusal")
        ) {
            self.end(at, TurnEnd::Normal);
            self.ended_message = message.id;
        }
    }

    fn tool_use(&mut self, block: Block, at: Millis) {
        let (Some(id), Some(name)) = (block.id, block.name) else {
            return;
        };
        let input = block.input.unwrap_or_default();
        if input["run_in_background"] == true && name == "Bash" {
            self.facts.background_commands.push(at);
        }
        let question = match name.as_str() {
            "AskUserQuestion" => Some(
                input["questions"][0]["question"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            ),
            "ExitPlanMode" => Some(String::new()),
            _ => None,
        };
        let call = ToolCall {
            detail: tool_detail(&input, self.facts.cwd.as_deref()),
            name,
        };
        self.facts.last_tool = Some(call.clone());
        self.facts.pending.push(PendingTool {
            id,
            call,
            started_at: at,
            timeout: input["timeout"].as_i64(),
            question,
            needs_approval: false,
        });
    }

    /// 処理中に届いた指示と通知は、`user` ではなくここに記録される。
    fn attachment(&mut self, line: Line, at: Option<Millis>) {
        let Some(attachment) = line.attachment else {
            return;
        };
        if attachment.kind.as_deref() != Some("queued_command") {
            return;
        }
        if let Some(prompt) = attachment.prompt {
            let text = prompt
                .as_str()
                .map_or_else(|| prompt.to_string(), str::to_owned);
            finish_background_agents(&mut self.facts, &text);
        }
        if let Some(at) = at {
            self.facts.last_io = at;
        }
    }

    fn is_ended(&self) -> bool {
        self.facts
            .turn
            .as_ref()
            .is_some_and(|turn| turn.ended.is_some())
    }

    fn start(&mut self, at: Millis) {
        start_turn(&mut self.facts, Some(at));
        self.ended_message = None;
        self.resumed_at = None;
    }

    fn end(&mut self, at: Millis, end: TurnEnd) {
        self.ended_message = None;
        self.resumed_at = None;
        self.facts.pending.clear();
        let started_at = self.facts.turn.as_ref().and_then(|turn| turn.started_at);
        self.facts.turn = Some(Turn {
            started_at,
            ended: Some((at, end)),
        });
        self.facts.end_is_copied = self.is_copied;
    }
}

/// 通知に含まれる `<task-id>` のエージェントを終わったものとする。通知でなければ `false`。
fn finish_background_agents(facts: &mut LogFacts, text: &str) -> bool {
    if !text.contains("<task-notification>") {
        return false;
    }
    for rest in text.split("<task-id>").skip(1) {
        if let Some((id, _)) = rest.split_once("</task-id>") {
            facts.background_agents.remove(id.trim());
        }
    }
    true
}

fn first_text(content: &Content) -> String {
    match content {
        Content::Text(text) => text.clone(),
        Content::Blocks(blocks) => blocks
            .iter()
            .find_map(|block| block.text.clone())
            .unwrap_or_default(),
    }
}

/// 制限の記録は手元に実例がない。知っている文に当てはまらなければ種類を「不明」にする。
fn api_error(error: Option<&str>, text: &str) -> TurnEnd {
    let lower = text.to_lowercase();
    let kind = if lower.contains("prompt is too long") || lower.contains("context limit") {
        LimitKind::Context
    } else if error.is_some_and(|error| error.contains("rate_limit")) {
        let resets = lower.contains("resets");
        if lower.contains("usage limit") || lower.contains("hit your") || resets {
            LimitKind::Usage
        } else if lower.contains("rate limit") {
            LimitKind::Rate
        } else {
            LimitKind::Unknown
        }
    } else {
        return TurnEnd::Failed;
    };

    // `...limit reached|1734567890` の形で、解除の時刻（秒）が付くことがある。
    let resets_at = text
        .rsplit_once('|')
        .and_then(|(_, seconds)| seconds.trim().parse::<Millis>().ok())
        .filter(|seconds| *seconds > 1_000_000_000)
        .map(|seconds| seconds * 1000);
    TurnEnd::Limited { kind, resets_at }
}

/// 一覧に出す主な引数。パスは作業ディレクトリからの相対にし、コマンドは1行目だけを使う。
pub(crate) fn tool_detail(input: &Value, cwd: Option<&Path>) -> Option<String> {
    for key in ["file_path", "notebook_path", "path"] {
        if let Some(path) = input[key].as_str() {
            return Some(relative_to(path, cwd));
        }
    }
    ["command", "url", "pattern", "query", "description", "skill"]
        .iter()
        .find_map(|key| input[key].as_str())
        .and_then(|text| text.lines().map(str::trim).find(|line| !line.is_empty()))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn time(second: u32) -> String {
        format!("2026-12-24T01:{:02}:{:02}.000Z", second / 60, second % 60)
    }

    fn ms(second: u32) -> Millis {
        parse_time(&time(second)).unwrap()
    }

    fn user(at: u32, text: &str) -> Value {
        json!({"type": "user", "timestamp": time(at), "sessionId": "s1", "cwd": "/w/app",
               "entrypoint": "cli", "message": {"role": "user", "content": text}})
    }

    fn assistant(at: u32, id: &str, stop: Option<&str>, block: Value) -> Value {
        json!({"type": "assistant", "timestamp": time(at),
               "message": {"id": id, "model": "claude-x", "stop_reason": stop, "content": [block],
                 "usage": {"input_tokens": 2, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 10}}})
    }

    fn text(text: &str) -> Value {
        json!({"type": "text", "text": text})
    }

    fn tool(id: &str, name: &str, input: Value) -> Value {
        json!({"type": "tool_use", "id": id, "name": name, "input": input})
    }

    fn result(at: u32, id: &str, result: Value) -> Value {
        json!({"type": "user", "timestamp": time(at), "toolUseResult": result,
               "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]}})
    }

    fn parse(lines: &[Value]) -> LogFacts {
        let mut parser = ClaudeParser::default();
        for line in lines {
            parser.push(line.to_string().as_bytes());
        }
        parser.facts
    }

    fn end(facts: &LogFacts) -> Option<&TurnEnd> {
        facts.turn.as_ref()?.ended.as_ref().map(|(_, end)| end)
    }

    #[test]
    fn a_turn_runs_from_the_prompt_to_the_end_of_the_reply() {
        let mut lines = vec![
            json!({"type": "ai-title", "aiTitle": "自動の題"}),
            user(0, "認証のテストを直して"),
            assistant(
                5,
                "m1",
                Some("tool_use"),
                tool("t1", "Edit", json!({"file_path": "/w/app/src/auth.ts"})),
            ),
        ];
        let facts = parse(&lines);
        assert_eq!(facts.session_id, "s1");
        assert_eq!(facts.title.as_deref(), Some("自動の題"));
        assert_eq!(facts.first_prompt.as_deref(), Some("認証のテストを直して"));
        assert_eq!(facts.context_tokens, Some(112));
        assert_eq!(facts.pending.len(), 1);
        assert_eq!(
            facts.last_tool.as_ref().unwrap().detail.as_deref(),
            Some("src/auth.ts")
        );
        assert_eq!(end(&facts), None);

        lines.push(result(9, "t1", json!({"filePath": "/w/app/src/auth.ts"})));
        lines.push(assistant(12, "m2", Some("end_turn"), text("直しました。")));
        let facts = parse(&lines);
        assert!(facts.pending.is_empty());
        assert!(facts.edited_files.contains(Path::new("/w/app/src/auth.ts")));
        assert_eq!(
            facts.turn,
            Some(Turn {
                started_at: Some(ms(0)),
                ended: Some((ms(12), TurnEnd::Normal))
            })
        );
        assert_eq!(facts.last_io, ms(12));
    }

    #[test]
    fn custom_title_wins_over_the_generated_one() {
        let facts = parse(&[
            json!({"type": "custom-title", "customTitle": "手で付けた題"}),
            json!({"type": "ai-title", "aiTitle": "自動の題"}),
        ]);
        assert_eq!(facts.title.as_deref(), Some("手で付けた題"));
    }

    #[test]
    fn lines_of_the_same_reply_do_not_reopen_the_turn() {
        let facts = parse(&[
            user(0, "説明して"),
            assistant(
                3,
                "m1",
                Some("end_turn"),
                json!({"type": "thinking", "thinking": "…"}),
            ),
            assistant(4, "m1", Some("end_turn"), text("説明です。")),
        ]);
        assert_eq!(end(&facts), Some(&TurnEnd::Normal));
        assert_eq!(facts.turn.unwrap().started_at, Some(ms(0)));
        assert_eq!(facts.last_text.as_deref(), Some("説明です。"));
    }

    /// T3 Code は、会話を分岐すると、写した最後に「今終わった」という行を付ける。
    #[test]
    fn an_end_copied_from_another_conversation_is_told_apart() {
        let copy = |mut line: Value| {
            line["forkedFrom"] = json!({"sessionId": "s0"});
            line
        };
        let mut lines = vec![
            copy(user(0, "直して")),
            copy(assistant(3, "m1", Some("end_turn"), text("途中です。"))),
        ];
        let facts = parse(&lines);
        assert_eq!(end(&facts), Some(&TurnEnd::Normal));
        assert!(facts.end_is_copied);

        lines.push(user(5, "こんにちは"));
        lines.push(assistant(7, "m2", Some("end_turn"), text("こんにちは。")));
        assert!(!parse(&lines).end_is_copied);
    }

    #[test]
    fn a_new_reply_after_the_end_reopens_the_turn() {
        let facts = parse(&[
            user(0, "進めて"),
            assistant(3, "m1", Some("end_turn"), text("待ちます。")),
            assistant(
                60,
                "m2",
                Some("tool_use"),
                tool("t1", "Bash", json!({"command": "ls"})),
            ),
        ]);
        assert_eq!(
            facts.turn,
            Some(Turn {
                started_at: Some(ms(60)),
                ended: None
            })
        );
    }

    #[test]
    fn a_turn_resumed_by_a_hook_starts_at_the_hook() {
        let mut hook = user(50, "Stop hook feedback");
        hook["isMeta"] = json!(true);
        let facts = parse(&[
            user(0, "進めて"),
            assistant(3, "m1", Some("end_turn"), text("終わりました。")),
            hook,
            assistant(60, "m2", Some("end_turn"), text("直しました。")),
        ]);
        assert_eq!(facts.turn.unwrap().started_at, Some(ms(50)));
    }

    #[test]
    fn interruption_wins_over_the_synthetic_reply() {
        let synthetic = json!({"type": "assistant", "timestamp": time(6),
            "message": {"id": "x", "model": "<synthetic>", "stop_reason": "stop_sequence",
              "usage": {"input_tokens": 0}, "content": [{"type": "text", "text": "No response requested."}]}});
        let facts = parse(&[
            user(0, "進めて"),
            assistant(3, "m1", None, text("始めます。")),
            user(5, "[Request interrupted by user]"),
            synthetic.clone(),
        ]);
        assert_eq!(end(&facts), Some(&TurnEnd::Interrupted));
        assert_eq!(facts.context_tokens, Some(112));

        let facts = parse(&[user(0, "進めて"), synthetic]);
        assert_eq!(end(&facts), Some(&TurnEnd::Failed));
    }

    #[test]
    fn slash_commands_and_meta_lines_do_not_start_a_turn() {
        let mut meta = user(1, "Caveat");
        meta["isMeta"] = json!(true);
        let mut summary = user(2, "これまでの要約");
        summary["isCompactSummary"] = json!(true);
        let facts = parse(&[
            meta,
            summary,
            user(3, "<command-name>/model</command-name>"),
            user(4, "<local-command-stdout>ok</local-command-stdout>"),
        ]);
        assert_eq!(facts.turn, None);
        assert_eq!(facts.first_prompt, None);
    }

    #[test]
    fn background_agents_are_closed_by_either_kind_of_notification() {
        let launch = |id: &str| result(2, id, json!({"status": "async_launched", "agentId": id}));
        let note = |id: &str| {
            format!("<task-notification>\n<task-id>{id}</task-id>\n</task-notification>")
        };
        let facts = parse(&[
            user(0, "並列で調べて"),
            launch("a1"),
            launch("a2"),
            json!({"type": "attachment", "timestamp": time(5),
                   "attachment": {"type": "queued_command", "prompt": note("a1")}}),
            assistant(6, "m1", Some("end_turn"), text("待っています。")),
        ]);
        assert_eq!(facts.background_agents.keys().collect::<Vec<_>>(), ["a2"]);

        let facts = parse(&[
            user(0, "並列で調べて"),
            launch("a2"),
            assistant(6, "m1", Some("end_turn"), text("待っています。")),
            user(30, &note("a2")),
        ]);
        assert!(facts.background_agents.is_empty());
        assert_eq!(facts.turn.unwrap().started_at, Some(ms(30)));
        assert_eq!(facts.first_prompt.as_deref(), Some("並列で調べて"));
    }

    #[test]
    fn api_errors_are_split_into_failures_and_limits() {
        let error = |error: &str, message: &str| {
            json!({"type": "assistant", "timestamp": time(5), "isApiErrorMessage": true, "error": error,
                   "message": {"id": "e", "model": "<synthetic>", "content": [{"type": "text", "text": message}]}})
        };
        let limited = |kind, resets_at| TurnEnd::Limited { kind, resets_at };
        let cases = [
            (
                "authentication_failed",
                "Please run /login",
                TurnEnd::Failed,
            ),
            (
                "rate_limit",
                "Claude AI usage limit reached|1766600000",
                limited(LimitKind::Usage, Some(1_766_600_000_000)),
            ),
            (
                "rate_limit",
                "API Error: Rate limit exceeded",
                limited(LimitKind::Rate, None),
            ),
            ("rate_limit", "Error", limited(LimitKind::Unknown, None)),
            (
                "invalid_request",
                "Prompt is too long",
                limited(LimitKind::Context, None),
            ),
        ];
        for (kind, message, expected) in cases {
            let facts = parse(&[user(0, "進めて"), error(kind, message)]);
            assert_eq!(end(&facts), Some(&expected), "{message}");
        }
    }

    #[test]
    fn questions_timeouts_and_background_commands_are_kept() {
        let facts = parse(&[
            user(0, "進めて"),
            assistant(
                1,
                "m1",
                Some("tool_use"),
                tool(
                    "t1",
                    "Bash",
                    json!({"command": "pnpm dev", "run_in_background": true, "timeout": 900000}),
                ),
            ),
            assistant(
                2,
                "m1",
                Some("tool_use"),
                tool(
                    "t2",
                    "AskUserQuestion",
                    json!({"questions": [{"question": "どちらにしますか？"}]}),
                ),
            ),
        ]);
        assert_eq!(facts.background_commands, [ms(1)]);
        assert_eq!(facts.pending[0].timeout, Some(900_000));
        assert_eq!(
            facts.pending[1].question.as_deref(),
            Some("どちらにしますか？")
        );
    }

    #[test]
    fn running_processes_are_read_from_the_session_files() {
        let home = tempfile::tempdir().unwrap();
        assert!(claude_processes(home.path()).is_err());

        let dir = home.path().join("sessions");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("10.json"),
            r#"{"pid":10,"sessionId":"a","startedAt":5,"status":"waiting",
                "waitingFor":"permission prompt","statusUpdatedAt":7}"#,
        )
        .unwrap();
        fs::write(dir.join("11.json"), r#"{"pid":11,"#).unwrap();
        fs::write(dir.join("note.txt"), "x").unwrap();
        assert_eq!(
            claude_processes(home.path()).unwrap(),
            [ClaudeProcess {
                pid: 10,
                session_id: "a".into(),
                started_at: 5,
                activity: Some(Activity::Asking { since: Some(7) })
            }]
        );
    }

    #[test]
    fn broken_and_unknown_lines_are_ignored() {
        let mut parser = ClaudeParser::default();
        for line in [
            &b"{broken"[..],
            b"",
            b"[]",
            br#"{"type":"future-event","payload":[1]}"#,
            br#"{"type":"user","timestamp":"bad","message":{"content":"x"}}"#,
        ] {
            parser.push(line);
        }
        assert_eq!(parser.facts.turn, None);
    }
}
