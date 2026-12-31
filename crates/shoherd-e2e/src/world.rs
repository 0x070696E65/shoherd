//! 一時フォルダに置く匿名のデータ。

use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rusqlite::Connection;
use serde_json::{Value, json};
use shoherd_adapters::HarnessHomes;
use shoherd_core::Millis;
use shoherd_service::{Ports, PublicApi, PublicPorts, Service};

use crate::fake::{Fake, PROGRAM};

pub const MINUTE: Millis = 60_000;

pub struct World {
    pub root: PathBuf,
    pub fake: Fake,
}

pub fn now() -> Millis {
    jiff::Timestamp::now().as_millisecond()
}

/// ログに書く時刻。`ago` はミリ秒
pub fn ago(ago: Millis) -> String {
    jiff::Timestamp::from_millisecond(now() - ago)
        .unwrap()
        .to_string()
}

impl World {
    pub fn new(root: &Path) -> io::Result<Self> {
        let fake = Fake::new(root)?;
        let root = root.canonicalize()?;
        for dir in [
            "claude/projects",
            "claude/sessions",
            "codex/sessions",
            "work",
        ] {
            fs::create_dir_all(root.join(dir))?;
        }
        fs::write(root.join(PROGRAM), "")?;
        Ok(Self { root, fake })
    }

    pub fn homes(&self) -> HarnessHomes {
        HarnessHomes {
            claude: self.root.join("claude"),
            codex: self.root.join("codex"),
            t3: vec![self.root.join("t3")],
            orca: vec![self.root.join("orca")],
            cmux: self.root.join("cmux"),
            gemini: self.root.join("gemini"),
            grok: self.root.join("grok"),
            opencode: self.root.join("opencode"),
            opencode_config: self.root.join("opencode-config"),
            others: Vec::new(),
        }
    }

    pub fn service(&self, language: &str, grace: Duration, read_only: bool) -> Service {
        let ports = Ports {
            signals: Box::new(self.fake.clone()),
            trash: Box::new(self.fake.clone()),
            opener: Box::new(self.fake.clone()),
            desktop: Box::new(self.fake.clone()),
            agent: Box::new(self.fake.clone()),
            updater: Box::new(self.fake.clone()),
            traffic: Box::new(self.fake.clone()),
            resolver: Arc::new(self.fake.clone()),
            now: Box::new(now),
            grace,
            home: Some(self.root.join("work")),
            system_language: language.into(),
        };
        Service::new(
            self.homes(),
            &self.root.join("config"),
            Box::new(self.fake.clone()),
            ports,
            read_only,
        )
    }

    /// `shoherd` コマンドと MCP の入口。アプリと同じ設定のフォルダを使う。
    pub fn public(&self) -> PublicApi {
        let ports = PublicPorts {
            opener: Box::new(self.fake.clone()),
            now: Box::new(now),
            home: Some(self.root.join("work")),
            system_language: "ja".into(),
        };
        let config = self.root.join("config");
        PublicApi::new(self.homes(), &config, Box::new(self.fake.clone()), ports)
    }

    /// Git のリポジトリに見えるフォルダ。
    pub fn repo(&self, name: &str) -> PathBuf {
        let path = self.root.join("work").join(name);
        fs::create_dir_all(path.join(".git")).unwrap();
        path
    }

    /// 本物の Git のリポジトリ。`node_modules` と `dist` は Git が無視する。
    pub fn git(&self, name: &str) -> PathBuf {
        let path = self.root.join("work").join(name);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(".gitignore"), "node_modules\ndist\n").unwrap();
        fs::write(path.join("package.json"), "{}").unwrap();
        for args in [&["init", "-q"][..], &["add", "."]] {
            let git = Command::new("git").arg("-C").arg(&path).args(args).status();
            assert!(git.unwrap().success());
        }
        path
    }

    /// 容量の画面に出る大きさのフォルダ。`count` は、中に置く 1 MB あまりのファイルの数
    pub fn folder(&self, path: &Path, count: usize) {
        // 複製なら、対応したファイルシステムではディスクに何度も書かない。
        let source = self.root.join("block");
        if !source.exists() {
            fs::write(&source, "x".repeat(1_200_000)).unwrap();
        }
        fs::create_dir_all(path).unwrap();
        for number in 0..count {
            fs::copy(&source, path.join(number.to_string())).unwrap();
        }
    }

    pub fn write(&self, path: &Path, text: &str, ago: Millis) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        touch(path, ago);
    }

    /// DB に保存した、OpenCode の会話。アーカイブ済みなので、一覧には出ない。
    pub fn opencode_history(&self, cwd: &Path, id: &str, parent: Option<&str>, title: &str) {
        let folder = self.homes().opencode;
        fs::create_dir_all(&folder).unwrap();
        let db = Connection::open(folder.join("opencode.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT,
               time_updated INTEGER, time_busy INTEGER, time_idle INTEGER, idle_outcome TEXT,
               time_compacting INTEGER, time_archived INTEGER);
             CREATE TABLE IF NOT EXISTS session_message (id TEXT, session_id TEXT, type TEXT, seq INTEGER,
               time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE IF NOT EXISTS session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT,
               time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE IF NOT EXISTS credential (id TEXT);",
        )
        .unwrap();
        let (cwd, at) = (cwd.display().to_string(), now() - 90 * MINUTE);
        let sql = "INSERT INTO session_v2 VALUES (?4, ?5, ?1, ?2, ?3, ?3, ?3, 'succeeded', \
            NULL, ?3)";
        db.execute(sql, (cwd, title, at, id, parent)).unwrap();
        let sql = "INSERT INTO session_part VALUES ('m', ?3, 0, 'text', ?1, ?1, ?2)";
        db.execute(sql, (at, "x".repeat(3000), id)).unwrap();
    }

    /// OpenCode の会話が続いたことにする。
    pub fn opencode_touch(&self, id: &str) {
        let db = Connection::open(self.homes().opencode.join("opencode.db")).unwrap();
        let sql = "UPDATE session_v2 SET time_updated = time_updated + 1 WHERE id = ?1";
        assert_eq!(db.execute(sql, [id]).unwrap(), 1);
    }

    pub fn append(&self, path: &Path, lines: &[Value], ago: Millis) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
        touch(path, ago);
    }

    /// Claude Code の会話の最後に、返答を続ける。
    pub fn reply(&self, log: &Path, text: &str) {
        let written = fs::read_to_string(log).unwrap_or_default();
        let last = written.lines().rev().find_map(|line| {
            let line: Value = serde_json::from_str(line).ok()?;
            line["uuid"].is_string().then(|| line["uuid"].clone())
        });
        let mut line = claude::reply(0, text);
        line["parentUuid"] = json!(last);
        line["uuid"] = json!(format!("row-{}", written.lines().count()));
        self.append(log, &[line], 0);
    }

    /// Claude Code の会話ログの場所。
    pub fn claude_log(&self, cwd: &Path, id: &str) -> PathBuf {
        let folder = cwd.to_str().unwrap().replace(['/', '.', '_'], "-");
        self.root
            .join("claude/projects")
            .join(folder)
            .join(format!("{id}.jsonl"))
    }

    pub fn codex_log(&self, id: &str) -> PathBuf {
        let name = format!("codex/sessions/2026/12/24/rollout-2026-12-24T00-00-00-{id}.jsonl");
        self.root.join(name)
    }

    /// 実行中の Claude Code。プロセスと、その記録を置く。
    pub fn run_claude(&self, pid: u32, id: &str, started_at: Millis) {
        self.fake.start(pid, 1, started_at, &["claude"]);
        self.record_claude(pid, id, started_at);
    }

    pub fn record_claude(&self, pid: u32, id: &str, started_at: Millis) {
        let record =
            json!({"pid": pid, "sessionId": id, "startedAt": started_at, "status": "busy"});
        let path = self.root.join(format!("claude/sessions/{pid}.json"));
        fs::write(path, record.to_string()).unwrap();
    }
}

pub fn touch(path: &Path, ago: Millis) {
    let time = SystemTime::now() - Duration::from_millis(ago.unsigned_abs());
    let times = FileTimes::new().set_modified(time);
    File::options()
        .append(true)
        .open(path)
        .unwrap()
        .set_times(times)
        .unwrap();
}

/// Claude Code のログの行。
pub mod claude {
    use super::{Millis, Path, Value, ago, json};

    pub fn prompt(at: Millis, cwd: &Path, id: &str, text: &str) -> Value {
        json!({"type": "user", "timestamp": ago(at), "cwd": cwd, "sessionId": id, "entrypoint": "cli",
               "message": {"role": "user", "content": text}})
    }

    pub fn title(text: &str) -> Value {
        json!({"type": "ai-title", "aiTitle": text})
    }

    pub fn call(at: Millis, tool: &str, input: &Value) -> Value {
        json!({"type": "assistant", "timestamp": ago(at), "message": {"id": "call", "stop_reason": "tool_use",
               "usage": {"input_tokens": 1000, "cache_read_input_tokens": 41_000},
               "content": [{"type": "tool_use", "id": "t", "name": tool, "input": input}]}})
    }

    /// `cwd` で動かし、`ended` に終わったコマンド。この間にできたフォルダは、エージェントが作ったものになる。
    pub fn command(started: Millis, ended: Millis, cwd: &Path) -> [Value; 2] {
        let [mut call, _] = called(started, "run", "Bash", &json!({"command": "make"}), "");
        call["cwd"] = json!(cwd);
        let [_, result] = called(ended, "run", "Bash", &json!({}), "");
        [call, result]
    }

    pub fn reply(at: Millis, text: &str) -> Value {
        json!({"type": "assistant", "timestamp": ago(at), "message": {"id": format!("end{at}"), "stop_reason": "end_turn",
               "usage": {"input_tokens": 1000, "cache_read_input_tokens": 41_000},
               "content": [{"type": "text", "text": text}]}})
    }

    /// モデルへの依頼と、その応答。
    pub fn asked(started: Millis, ended: Millis, id: &str) -> [Value; 2] {
        let model = "claude-opus-5-6";
        let mut reply = reply(ended, "確かめました。");
        reply["requestId"] = json!(format!("req_{id}"));
        reply["message"]["model"] = json!(model);
        reply["message"]["usage"]["output_tokens"] = json!(1800);
        let request = json!({"type": "api-request", "id": id, "timestamp": ago(started), "params": {"model": model}});
        [request, reply]
    }

    /// 混んでいて断られた依頼。
    pub fn busy(started: Millis, ended: Millis) -> [Value; 2] {
        let [request, _] = asked(started, ended, "busy");
        let error = json!({"type": "system", "subtype": "api_error", "timestamp": ago(ended),
                           "retryAttempt": 1, "error": {"message": "529 overloaded"}});
        [request, error]
    }

    pub fn interrupted(at: Millis) -> Value {
        json!({"type": "user", "timestamp": ago(at), "message": {"role": "user",
               "content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
    }

    pub fn limited(at: Millis, text: &str) -> Value {
        json!({"type": "assistant", "timestamp": ago(at), "isApiErrorMessage": true, "error": "rate_limit",
               "message": {"id": "limit", "model": "<synthetic>", "stop_reason": "stop_sequence",
               "content": [{"type": "text", "text": text}]}})
    }

    /// ツールの呼び出し1つと、その結果。
    pub fn called(at: Millis, id: &str, tool: &str, input: &Value, result: &str) -> [Value; 2] {
        let mut call = call(at, tool, input);
        call["message"]["id"] = json!(format!("call-{id}"));
        call["message"]["content"][0]["id"] = json!(id);
        let result = json!({"type": "user", "timestamp": ago(at), "message": {"role": "user",
            "content": [{"type": "tool_result", "tool_use_id": id, "content": result}]}});
        [call, result]
    }

    /// 送った文。`kind` は `skill_listing` など
    pub fn note(at: Millis, kind: &str, text: &str) -> Value {
        json!({"type": "attachment", "timestamp": ago(at), "attachment": {"type": kind},
               "rendered": [{"content": text}]})
    }

    pub fn instructions(at: Millis, path: &Path, text: &str) -> Value {
        let mut row = note(at, "instructions", text);
        row["attachment"]["files"] = json!([{"path": path}]);
        row
    }

    /// システムプロンプトとツールの定義。
    pub fn snapshot(at: Millis, system: &str, tools: &[(&str, &str)]) -> Value {
        let tools = tools.iter().map(|(name, description)| {
            json!({"name": name, "description": description, "schema": {"type": "object"}})
        });
        json!({"type": "attachment", "timestamp": ago(at), "attachment": {
            "type": "prompt_snapshot", "systemPrompt": [system], "tools": tools.collect::<Vec<_>>()}})
    }

    /// 会話を圧縮し、要約を入れる。
    pub fn compacted(at: Millis, summary: &str) -> [Value; 2] {
        let boundary =
            json!({"type": "system", "subtype": "compact_boundary", "timestamp": ago(at)});
        let summary = json!({"type": "user", "timestamp": ago(at), "isCompactSummary": true,
                             "message": {"role": "user", "content": summary}});
        [boundary, summary]
    }

    /// 1本につながった会話にする。
    pub fn chain(mut lines: Vec<Value>) -> Vec<Value> {
        let mut last = Value::Null;
        for (number, line) in lines.iter_mut().enumerate() {
            // 題名など、会話でない行には付かない。
            if line["timestamp"].is_string() {
                line["parentUuid"] = last;
                line["uuid"] = json!(format!("row-{number}"));
                last = line["uuid"].clone();
            }
        }
        lines
    }

    /// `kind` は `create` か `update`
    pub fn change(at: Millis, path: &Path, kind: &str) -> Value {
        json!({"type": "user", "timestamp": ago(at), "toolUseResult": {"type": kind, "filePath": path},
               "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t"}]}})
    }
}

/// agy の記録。
pub mod agy {
    use rusqlite::Connection;

    use super::{Millis, Path, World, ago, json, touch};

    /// 1度の指示で終わった会話。`app` は `gemini/antigravity-cli` のような、アプリのフォルダ。
    pub fn finished(world: &World, app: &Path, cwd: &Path, id: &str, ended: Millis, parent: &str) {
        let log = app.join(format!(
            "brain/{id}/.system_generated/logs/transcript.jsonl"
        ));
        let lines = [
            json!({"type": "USER_INPUT", "status": "DONE", "created_at": ago(ended + super::MINUTE),
                   "content": "<USER_REQUEST>\n直して\n</USER_REQUEST>"}),
            json!({"type": "PLANNER_RESPONSE", "status": "DONE", "created_at": ago(ended), "content": "直しました。"}),
        ];
        world.append(&log, &lines, ended);
        world.write(&app.join(format!("annotations/{id}.pbtxt")), "x", ended);

        let steps = app.join(format!("conversations/{id}.db"));
        std::fs::create_dir_all(steps.parent().unwrap()).unwrap();
        let db = Connection::open(&steps).unwrap();
        db.execute_batch("CREATE TABLE steps (idx, status); INSERT INTO steps VALUES (0, 3);")
            .unwrap();
        drop(db);
        touch(&steps, ended);

        let list = Connection::open(app.join("conversation_summaries.db")).unwrap();
        list.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id, title,
               workspace_uris, status, not_fully_idle, parent_conversation_id, nesting_depth, app_data_dir,
               project_id);",
        )
        .unwrap();
        let folders = json!([format!("file://{}", cwd.display())]).to_string();
        list.execute(
            "INSERT INTO conversation_summaries VALUES
               (?, '一覧の修正', ?, 'CASCADE_RUN_STATUS_IDLE', 0, ?, ?, '', '')",
            (id, folders, parent, i64::from(!parent.is_empty())),
        )
        .unwrap();
    }

    /// 応答を作ったときに送った内容。`conversations/<会話 ID>.db` の `gen_metadata` に残る。
    ///
    /// `reply` は、返ってきた応答の、会話ログでの番号。
    pub fn request(prompt: &str, reply: u8) -> Vec<u8> {
        let section = |name: &str, text: &str| field(16, [field(1, name), field(2, text)].concat());
        let tool = [field(1, "run_command"), field(2, "動かす"), field(3, "{}")];
        // 始めの2バイトは、利用者の発言であることを表す。
        let message = [vec![2 << 3, 1], field(3, prompt)];
        let sent = [
            field(2, message.concat()),
            field(8, tool.concat()),
            section("identity", "agy として動く"),
            section("user_rules", "速さを測ってから直す"),
            section("skills", "計測の手順"),
        ];
        [field(1, sent.concat()), field(2, [reply])].concat()
    }

    /// protobuf の1項目。番号と長さを、いつも2バイトで書く。
    fn field(id: u16, value: impl AsRef<[u8]>) -> Vec<u8> {
        let value = value.as_ref();
        let two = |number: usize| [(number & 0x7f) as u8 | 0x80, (number >> 7) as u8];
        let key = two(usize::from(id) << 3 | 2);
        [&key, &two(value.len()), value].concat()
    }
}

/// Grok の記録の行。
pub mod grok {
    use super::{Millis, Path, World, ago, json, now};

    /// 1度の指示で終わった会話。
    pub fn finished(world: &World, cwd: &Path, id: &str, ended: Millis, title: &str, text: &str) {
        let started = ended + super::MINUTE;
        let folder = world.root.join("grok/sessions/w").join(id);
        let summary = json!({"info": {"id": id, "cwd": cwd}, "generated_title": title});
        world.write(&folder.join("summary.json"), &summary.to_string(), ended);
        let events = [
            json!({"ts": ago(started), "type": "turn_started"}),
            json!({"ts": ago(ended), "type": "turn_ended", "outcome": "completed"}),
        ];
        world.append(&folder.join("events.jsonl"), &events, ended);
        let update = |at: Millis, kind: &str, text: &str| {
            let update = json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}});
            let at = now() - at;
            json!({"timestamp": at / 1000, "method": "session/update",
                   "params": {"update": update, "_meta": {"agentTimestampMs": at}}})
        };
        let updates = [
            update(started - 1000, "user_message_chunk", title),
            update(ended, "agent_message_chunk", text),
        ];
        world.append(&folder.join("updates.jsonl"), &updates, ended);

        let user = |reason: Option<&str>, text: &str| {
            let content = json!([{"type": "text", "text": text}]);
            json!({"type": "user", "content": content, "synthetic_reason": reason})
        };
        let rules = format!("## From: {}/AGENTS.md\n表で書く", cwd.display());
        let history = [
            json!({"type": "system", "content": "Grok として動く"}),
            user(None, "<user_info>\nmacOS\n</user_info>"),
            user(Some("project_instructions"), &rules),
            user(
                Some("system_reminder"),
                "The following skills are available",
            ),
            user(None, &format!("<user_query>\n{title}\n</user_query>")),
            json!({"type": "assistant", "content": text}),
        ];
        world.append(&folder.join("chat_history.jsonl"), &history, ended);
    }
}

/// Codex のログの行。
pub mod codex {
    use super::{Millis, Path, Value, ago, json};

    fn line(at: Millis, kind: &str, payload: &Value) -> Value {
        json!({"type": kind, "timestamp": ago(at), "payload": payload})
    }

    pub fn start(at: Millis, id: &str, cwd: &Path, originator: &str, text: &str) -> Vec<Value> {
        vec![
            line(
                at,
                "session_meta",
                &json!({"id": id, "cwd": cwd, "originator": originator, "timestamp": ago(at),
                "source": "cli", "thread_source": "user"}),
            ),
            line(
                at,
                "event_msg",
                &json!({"type": "task_started", "turn_id": "t"}),
            ),
            line(
                at,
                "event_msg",
                &json!({"type": "user_message", "message": text}),
            ),
        ]
    }

    pub fn usage(at: Millis, tokens: u64) -> Value {
        line(
            at,
            "event_msg",
            &json!({"type": "token_count", "info": {"last_token_usage": {"total_tokens": tokens}}}),
        )
    }

    pub fn complete(at: Millis, text: &str) -> Value {
        line(
            at,
            "event_msg",
            &json!({"type": "task_complete", "last_agent_message": text}),
        )
    }
}
