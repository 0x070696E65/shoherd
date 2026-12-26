//! Antigravity に、ACP（Agent Client Protocol）で頼む。
//!
//! やり取りの規則は `specs/Acp.tla` で検査する。

use std::env;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ChildStdin;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use capataz_core::Harness;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::{Answer, AskError, Choice, Folder, Tool, temporary_name};
use crate::command::{Running, prepare};
use crate::inspect::{Model, known_efforts, with_version};

/// 入力を閉じてから、自分で終わるのを待つ時間
const GRACE: Duration = Duration::from_secs(3);
/// ログインしていないときのエラーの番号
const SIGNED_OUT: i64 = -32000;
/// 前に動かしたときに消せなかったフォルダを、消してよくなるまでの時間
const STALE: Duration = Duration::from_secs(60 * 60);
/// agy の作業データを置く場所。ホームからの相対パスでしか渡せない。
#[cfg(target_os = "macos")]
const DATA: &str = "Library/Caches/com.hukusuke1007.capataz/agy";
#[cfg(not(target_os = "macos"))]
const DATA: &str = ".cache/capataz/agy";

#[derive(Debug, PartialEq, Eq)]
enum Failure {
    Timeout,
    SignedOut,
    Failed,
}

impl From<Failure> for AskError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Timeout => Self::Timeout,
            Failure::SignedOut | Failure::Failed => Self::Failed,
        }
    }
}

/// ログインしているかと、選べるモデル。
pub fn inspect(tool: &Tool, limit: Duration) -> (Option<bool>, Vec<Model>) {
    let opened = Session::open(tool, limit);
    match &opened {
        Ok(session) => (Some(true), models_in(&session.options)),
        Err(Failure::SignedOut) => (Some(false), Vec::new()),
        Err(_) => (None, Vec::new()),
    }
}

pub fn ask(
    tool: &Tool,
    choice: &Choice,
    prompt: &str,
    schema: &Value,
    limit: Duration,
) -> Result<Answer, AskError> {
    let mut session = Session::open(tool, limit)?;
    if let Some(model) = &choice.model {
        session.choose("model", model)?;
    }
    if let Some(effort) = choice.effort {
        session.choose("thought_level", effort.name())?;
    }
    let text = session.prompt(&format!(
        "{prompt}\nDo not use any tools. \
         Answer only with one JSON value that follows this JSON Schema:\n{schema}\n"
    ))?;
    Ok(Answer {
        value: json_in(&text).ok_or(AskError::Failed)?,
        model: current(&session.options, "model"),
    })
}

/// 始めた会話。フォルダは相手が使っているので、相手が終わってから消えるように後ろに置く。
struct Session {
    peer: Peer,
    id: String,
    /// モデルや深さの選択肢と、今の値
    options: Value,
    _data: DataFolder,
    _work: Folder,
}

impl Session {
    fn open(tool: &Tool, limit: Duration) -> Result<Self, Failure> {
        debug_assert_eq!(tool.harness, Harness::Agy);
        let deadline = Instant::now() + limit;
        let home = env::home_dir().ok_or(Failure::Failed)?;
        let work = Folder::new().map_err(|_| Failure::Failed)?;
        let data = DataFolder::new(&home).map_err(|_| Failure::Failed)?;
        let mut command = prepare(tool).ok_or(Failure::Failed)?;
        command
            .current_dir(&work.0)
            // 会話を利用者の履歴に残さず、利用者の指示や設定も読ませない。
            .args(["acp", "--gemini-dir", &data.relative, "--sandbox"])
            .arg("--include-default-customizations=false");
        let running = Running::start(command).map_err(|_| Failure::Failed)?;
        let mut peer = Peer::new(running, deadline)?;
        let hello = json!({"protocolVersion": 1, "clientCapabilities": {}});
        peer.call("initialize", &hello)?;
        let mut opened = peer.call("session/new", &json!({"cwd": work.0, "mcpServers": []}))?;
        let id = opened["sessionId"].as_str().ok_or(Failure::Failed)?;
        Ok(Self {
            id: id.to_owned(),
            options: opened["configOptions"].take(),
            peer,
            _data: data,
            _work: work,
        })
    }

    /// 切り替わったことを、相手の返事で確かめる。
    fn choose(&mut self, option: &str, value: &str) -> Result<(), Failure> {
        let choice = json!({"sessionId": self.id, "configId": option, "value": value});
        let mut chosen = self.peer.call("session/set_config_option", &choice)?;
        self.options = chosen["configOptions"].take();
        let is_chosen = current(&self.options, option).as_deref() == Some(value);
        is_chosen.then_some(()).ok_or(Failure::Failed)
    }

    /// 最後まで答えたときだけ、その文を返す。
    fn prompt(&mut self, text: &str) -> Result<String, Failure> {
        let text = json!([{"type": "text", "text": text}]);
        let prompt = json!({"sessionId": self.id, "prompt": text});
        self.peer.text.clear();
        let ended = self.peer.call("session/prompt", &prompt)?;
        if ended["stopReason"] != "end_turn" {
            return Err(Failure::Failed);
        }
        Ok(std::mem::take(&mut self.peer.text))
    }
}

/// 1行に1つの JSON で話す相手。
struct Peer {
    running: Running,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    deadline: Instant,
    calls: u64,
    /// 相手が書いた文
    text: String,
}

impl Peer {
    fn new(mut running: Running, deadline: Instant) -> Result<Self, Failure> {
        let input = running.0.stdin.take();
        let output = running.0.stdout.take().ok_or(Failure::Failed)?;
        let (sender, lines) = channel();
        // 相手が終わるか、`Peer` が捨てられると終わる。
        thread::spawn(move || {
            let mut lines = BufReader::new(output).lines().map_while(Result::ok);
            lines.try_for_each(|line| sender.send(line))
        });
        Ok(Self {
            running,
            input,
            lines,
            deadline,
            calls: 0,
            text: String::new(),
        })
    }

    /// 頼み、返事が来るまでの間に届いたものにも応える。
    fn call(&mut self, method: &str, params: &Value) -> Result<Value, Failure> {
        self.calls += 1;
        let id = self.calls;
        self.send(&json!({"id": id, "method": method, "params": params}))?;
        loop {
            let mut message = self.receive()?;
            if message["method"].is_string() {
                self.respond(&message)?;
            } else if message["id"] == id {
                return match message["error"]["code"].as_i64() {
                    Some(SIGNED_OUT) => Err(Failure::SignedOut),
                    Some(_) => Err(Failure::Failed),
                    None => Ok(message["result"].take()),
                };
            }
        }
    }

    /// 相手からの知らせと頼みごと。許可は必ず断り、ほかの頼みごとも引き受けない。
    fn respond(&mut self, message: &Value) -> Result<(), Failure> {
        let (id, params) = (&message["id"], &message["params"]);
        if id.is_null() {
            let update = &params["update"];
            if update["sessionUpdate"] == "agent_message_chunk"
                && let Some(text) = update["content"]["text"].as_str()
            {
                self.text.push_str(text);
            }
            return Ok(());
        }
        if message["method"] != "session/request_permission" {
            let error = json!({"code": -32601, "message": "Method not found"});
            return self.send(&json!({"id": id, "error": error}));
        }
        let options = params["options"].as_array().into_iter().flatten();
        let mut rejecting = options.filter(|option| {
            let kind = option["kind"].as_str();
            kind.is_some_and(|kind| kind.starts_with("reject"))
        });
        let outcome = match rejecting.next() {
            Some(option) => json!({"outcome": "selected", "optionId": option["optionId"]}),
            None => json!({"outcome": "cancelled"}),
        };
        self.send(&json!({"id": id, "result": {"outcome": outcome}}))
    }

    fn send(&mut self, message: &Value) -> Result<(), Failure> {
        let mut message = message.clone();
        message["jsonrpc"] = "2.0".into();
        let input = self.input.as_mut().ok_or(Failure::Failed)?;
        let sent = input.write_all(format!("{message}\n").as_bytes());
        sent.map_err(|_| Failure::Failed)
    }

    fn receive(&mut self) -> Result<Value, Failure> {
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(Failure::Timeout),
                Err(RecvTimeoutError::Disconnected) => return Err(Failure::Failed),
            };
            // 決まりにない行が混ざっても、続きを読む。
            if let Ok(message) = serde_json::from_str(&line) {
                return Ok(message);
            }
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        // 入力を閉じると自分で後片付けをして終わる。終わらなければ `Running` が終わらせる。
        self.input = None;
        let _ = self.running.wait(Instant::now() + GRACE);
    }
}

/// agy が作業データを置くフォルダ。使い終わったら消す。
struct DataFolder {
    path: PathBuf,
    relative: String,
}

impl DataFolder {
    fn new(home: &Path) -> io::Result<Self> {
        let all = home.join(DATA);
        fs::create_dir_all(&all)?;
        remove_stale(&all);
        let relative = format!("{DATA}/{}", temporary_name());
        let path = home.join(&relative);
        fs::create_dir(&path)?;
        Ok(Self { path, relative })
    }
}

impl Drop for DataFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 途中で Capataz が終わると、フォルダが残る。
fn remove_stale(all: &Path) {
    for entry in fs::read_dir(all).into_iter().flatten().flatten() {
        let modified = entry.metadata().and_then(|metadata| metadata.modified());
        let age = modified.map(|at| SystemTime::now().duration_since(at));
        if age.is_ok_and(|age| age.is_ok_and(|age| age > STALE)) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigOption {
    id: String,
    current_value: Option<String>,
    #[serde(default)]
    options: Vec<ConfigValue>,
}

#[derive(Deserialize)]
struct ConfigValue {
    value: Value,
    #[serde(default)]
    name: String,
}

fn option_in(options: &Value, id: &str) -> Option<ConfigOption> {
    let mut all = options.as_array()?.iter();
    all.find(|option| option["id"] == id)
        .and_then(|option| ConfigOption::deserialize(option).ok())
        .filter(|option| option.id == id)
}

fn current(options: &Value, id: &str) -> Option<String> {
    option_in(options, id)?.current_value
}

fn models_in(options: &Value) -> Vec<Model> {
    let Some(models) = option_in(options, "model") else {
        return Vec::new();
    };
    let levels = option_in(options, "thought_level");
    let (values, usual) = levels.map_or_else(Default::default, |levels| {
        let values: Vec<_> = levels.options.into_iter().map(|one| one.value).collect();
        (values, levels.current_value)
    });
    let efforts = known_efforts(&values);
    let default_effort = usual.and_then(|usual| known_efforts(&[usual.into()]).pop());
    let all = models.options.into_iter().filter_map(|one| {
        let id = one.value.as_str()?.to_owned();
        Some(Model {
            name: with_version(&one.name, &id),
            suggested: models.current_value.as_ref() == Some(&id),
            id,
            efforts: efforts.clone(),
            default_effort: default_effort.or(efforts.first().copied()),
            older: false,
        })
    });
    all.collect()
}

/// 前置きや囲みが付いていても、中の JSON を取り出す。
fn json_in(text: &str) -> Option<Value> {
    let (start, end) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str(text.get(start..=end)?).ok()
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// 決めておいた行を返すだけの相手。受け取った行は `heard` に書く。
    fn peer(script: &str, limit: Duration) -> Peer {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        let running = Running::start(command).unwrap();
        Peer::new(running, Instant::now() + limit).unwrap()
    }

    const LIMIT: Duration = Duration::from_secs(10);

    #[test]
    fn permission_is_always_rejected_and_the_answer_is_put_together() {
        let dir = tempfile::tempdir().unwrap();
        let heard = dir.path().join("heard");
        let script = format!(
            r#"exec 3>'{}'
            read -r line; echo "$line" >&3
            echo 'starting up'
            echo '{{"method":"session/update","params":{{"update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"{{\"a\":"}}}}}}}}'
            echo '{{"id":"p","method":"session/request_permission","params":{{"options":[{{"optionId":"yes","kind":"allow_once"}},{{"optionId":"no","kind":"reject_once"}}]}}}}'
            read -r line; echo "$line" >&3
            echo '{{"id":"q","method":"session/request_permission","params":{{"options":[{{"optionId":"yes","kind":"allow_always"}}]}}}}'
            read -r line; echo "$line" >&3
            echo '{{"id":"f","method":"fs/read_text_file","params":{{"path":"/etc/hosts"}}}}'
            read -r line; echo "$line" >&3
            echo '{{"method":"session/update","params":{{"update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"1}}"}}}}}}}}'
            echo '{{"id":1,"result":{{"stopReason":"end_turn"}}}}'
            read -r line"#,
            heard.display()
        );
        let mut peer = peer(&script, LIMIT);
        let ended = peer.call("session/prompt", &json!({})).unwrap();
        assert_eq!(ended["stopReason"], "end_turn");
        assert_eq!(json_in(&peer.text), Some(json!({"a": 1})));
        drop(peer);

        let heard = fs::read_to_string(heard).unwrap();
        let heard: Vec<Value> = heard
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(heard[0]["method"], "session/prompt");
        assert_eq!(heard[1]["result"]["outcome"]["optionId"], "no");
        assert_eq!(heard[2]["result"]["outcome"]["outcome"], "cancelled");
        assert_eq!(heard[3]["error"]["code"], -32601);
        assert!(heard.iter().all(|line| line["jsonrpc"] == "2.0"));
    }

    #[test]
    fn failures_are_told_apart() {
        let reply = |code: i64| {
            format!(r#"read -r l; echo '{{"id":1,"error":{{"code":{code},"message":"x"}}}}'"#)
        };
        for (script, limit, failure) in [
            (reply(SIGNED_OUT), LIMIT, Failure::SignedOut),
            (reply(-32602), LIMIT, Failure::Failed),
            // 返事をせずに終わる。
            ("read -r l".into(), LIMIT, Failure::Failed),
            // 黙り込む。
            (
                "read -r l; read -r l".into(),
                Duration::from_millis(200),
                Failure::Timeout,
            ),
        ] {
            let mut peer = peer(&script, limit);
            assert_eq!(peer.call("session/new", &json!({})), Err(failure));
        }
    }

    #[test]
    fn a_peer_that_ignores_the_end_of_input_is_stopped() {
        let started = Instant::now();
        drop(peer("exec sleep 30", LIMIT));
        assert!(started.elapsed() < GRACE + Duration::from_secs(5));
    }

    #[test]
    fn models_and_efforts_are_read_from_the_options() {
        let options = json!([
            {"id": "model", "currentValue": "gemini-helium", "options": [
                {"value": "gemini-helium", "name": "Gemini Helium"},
                {"value": "gemini-4-hydrogen", "name": "Gemini Hydrogen"},
            ]},
            {"id": "thought_level", "currentValue": "high", "options": [
                {"value": "low", "name": "Low"}, {"value": "high", "name": "High"},
            ]},
            {"id": "future", "options": "?"},
        ]);
        let models = models_in(&options);
        let names: Vec<_> = models.iter().map(|model| model.name.as_str()).collect();
        assert_eq!(names, ["Gemini Helium", "Gemini 4 Hydrogen"]);
        assert!(models[0].suggested && !models[1].suggested);
        assert_eq!(models[1].default_effort, Some(crate::agent::Effort::High));
        assert!(models_in(&Value::Null).is_empty());
    }

    #[test]
    fn json_is_found_inside_a_reply() {
        for text in ["{\"a\":1}", "```json\n{\"a\":1}\n```", "Here: {\"a\":1}."] {
            assert_eq!(json_in(text), Some(json!({"a": 1})), "{text}");
        }
        for text in ["", "no", "}{", "{broken"] {
            assert_eq!(json_in(text), None, "{text}");
        }
    }

    #[test]
    fn the_data_folder_is_removed_after_use_and_leftovers_too() {
        let home = tempfile::tempdir().unwrap();
        let left = home.path().join(DATA).join("capataz-old");
        fs::create_dir_all(&left).unwrap();
        let old = SystemTime::now() - STALE * 2;
        fs::File::open(&left).unwrap().set_modified(old).unwrap();

        let folder = DataFolder::new(home.path()).unwrap();
        assert!(!left.exists());
        assert_eq!(home.path().join(&folder.relative), folder.path);
        fs::create_dir_all(folder.path.join("a/b")).unwrap();
        let path = folder.path.clone();
        drop(folder);
        assert!(!path.exists());
    }
}
