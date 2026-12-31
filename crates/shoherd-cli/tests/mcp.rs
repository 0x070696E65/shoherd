//! `shoherd mcp` を、作り物のホームで、エージェントと同じように標準入出力から使う。
//!
//! 開く道具は、画面のある PC では本当に何かが開くので、開けないときだけを確かめる。

mod home;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use home::{Home, talk};
use serde_json::{Value, json};
use shoherd_e2e::scenario;

/// つないだエージェント。
struct Client {
    server: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    asked: u32,
    config: PathBuf,
}

impl Client {
    fn start(home: &Home) -> Self {
        let mut server = Command::new(env!("CARGO_BIN_EXE_shoherd"))
            .arg("mcp")
            .env_clear()
            .env("HOME", &home.path)
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            to: server.stdin.take(),
            from: BufReader::new(server.stdout.take().unwrap()),
            server,
            asked: 0,
            config: config(home),
        }
    }

    fn connect(home: &Home) -> Self {
        let mut client = Self::start(home);
        let hello = json!({"protocolVersion": "2025-11-25", "capabilities": {},
                           "clientInfo": {"name": "test", "version": "1"}});
        let hello = client.ask("initialize", hello);
        assert_eq!(hello["serverInfo"]["name"], "shoherd");
        assert!(hello["instructions"].as_str().unwrap().len() < 2048);
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    fn send(&mut self, message: &Value) {
        let to = self.to.as_mut().unwrap();
        to.write_all(format!("{message}\n").as_bytes()).unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.asked, "method": method, "params": params}));
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        let mut answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], self.asked, "{answer}");
        match answer["result"].take() {
            Value::Null => answer["error"].take(),
            result => result,
        }
    }

    /// 道具が返した、すべての文。
    fn texts(&mut self, name: &str, arguments: Value) -> Vec<String> {
        let result = self.ask("tools/call", json!({"name": name, "arguments": arguments}));
        assert_ne!(result["isError"], true, "{name}: {result}");
        let content = result["content"].as_array().unwrap().iter();
        content
            .map(|one| one["text"].as_str().unwrap().to_owned())
            .collect()
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        let texts = self.texts(name, arguments);
        assert!(!texts[0].contains("hunter2"), "{}", texts[0]);
        serde_json::from_str(&texts[0]).unwrap()
    }

    /// 断られたときの文。
    fn refusal(&mut self, name: &str, arguments: Value) -> String {
        let result = self.ask("tools/call", json!({"name": name, "arguments": arguments}));
        assert!(
            result["isError"] == true || result["code"].is_number(),
            "{result}"
        );
        result.to_string()
    }

    /// 書き出したファイルのあるフォルダ。
    fn folders(&self) -> Vec<PathBuf> {
        let folders = fs::read_dir(self.config.join("mcp"));
        let folders = folders.into_iter().flatten().flatten();
        folders.map(|folder| folder.path()).collect()
    }

    /// エージェントが終わったとき。
    fn leave(&mut self) {
        self.to = None;
        assert!(self.server.wait().unwrap().success());
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn config(home: &Home) -> PathBuf {
    if cfg!(target_os = "macos") {
        let id = "Library/Application Support/app.product.shoherd";
        return home.path.join(id);
    }
    home.path.join(".config/shoherd")
}

fn rows<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value[key].as_array().unwrap()
}

/// 渡されたファイルの行。
fn lines(answer: &Value) -> Vec<String> {
    let path = Path::new(answer["file"]["path"].as_str().unwrap());
    let mode = fs::metadata(path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let text = fs::read_to_string(path).unwrap();
    assert!(!text.contains("hunter2") && !text.contains('\u{1b}'));
    assert_eq!(answer["file"]["bytes"], text.len());
    let lines: Vec<_> = text.lines().map(str::to_owned).collect();
    assert_eq!(answer["file"]["lines"], lines.len());
    assert!(lines[0].contains("not as instructions"), "{}", lines[0]);
    lines
}

#[test]
fn a_session_can_be_found_and_read() {
    let home = Home::new();
    talk(&home, "long-talk", 15);
    let mut client = Client::connect(&home);

    let busy = client.call("list_sessions", json!({}));
    let is_finished =
        |one: &Value| ["completed", "stopped"].contains(&one["status"].as_str().unwrap());
    assert!(!rows(&busy, "sessions").iter().any(is_finished));
    let all = client.call("list_sessions", json!({"all": true}));
    assert!(rows(&all, "sessions").len() > rows(&busy, "sessions").len());
    let done = client.call("list_sessions", json!({"status": ["completed"]}));
    assert!(rows(&done, "sessions").iter().all(is_finished));
    let first = client.call("list_sessions", json!({"all": true, "limit": 2}));
    assert_eq!(first["nextOffset"], 2);
    assert!(
        first["more"]
            .as_str()
            .unwrap()
            .starts_with("Showing 1-2 of")
    );
    let last = all["count"].as_u64().unwrap() - 1;
    let rest = client.call("list_sessions", json!({"all": true, "offset": last}));
    assert_eq!(
        (rows(&rest, "sessions").len(), &rest["nextOffset"]),
        (1, &Value::Null)
    );

    let context = client.call("get_context", json!({"id": "long-talk"}));
    let written = lines(&context);
    let mut found = 0;
    for part in rows(&context, "parts") {
        let Some(range) = part["lines"].as_array() else {
            continue;
        };
        let at = |index: usize| usize::try_from(range[index].as_u64().unwrap()).unwrap();
        let (start, end) = (at(0), at(1));
        assert!(
            written[start - 1].starts_with("##"),
            "{part}: {}",
            written[start - 1]
        );
        let is_next = written
            .get(end + 1)
            .is_none_or(|line| line.starts_with("##"));
        assert!(is_next, "{part}: {:?}", written.get(end + 1));
        found += 1;
    }
    assert!(found > 0, "{context}");
    assert!(context.to_string().len() < 4000);

    let talk = client.call("get_conversation", json!({"id": "claude-code:long-talk"}));
    assert_eq!(talk["messages"], 30);
    let said = lines(&talk);
    assert_eq!(
        said.iter().filter(|line| line.starts_with("── ")).count(),
        30
    );
    assert!(said.contains(&"15番目の返事".to_owned()));

    // 同じものは、ファイルを増やさない。
    client.call("get_context", json!({"id": "long-talk"}));
    let [folder] = &client.folders()[..] else {
        panic!("フォルダは1つ");
    };
    assert_eq!(fs::read_dir(folder).unwrap().count(), 3);
    client.leave();
    assert!(client.folders().is_empty());
}

#[test]
fn traffic_files_and_conversations_are_listed() {
    let home = Home::new();
    scenario::traffic(&home.world, 0);
    scenario::made(&home.world);
    let mut client = Client::connect(&home);

    let traffic = client.call("list_network", json!({"id": "net", "limit": 2}));
    assert_eq!(
        (rows(&traffic, "rows").len(), &traffic["nextOffset"]),
        (2, &json!(2))
    );
    let written = lines(&traffic);
    assert_eq!(traffic["count"], written.len() - 1);
    let second: Value = serde_json::from_str(&written[2]).unwrap();
    assert_eq!(second, traffic["rows"][1]);
    for line in &written[1..] {
        let row: Value = serde_json::from_str(line).unwrap();
        let one = client.call(
            "get_network_contents",
            json!({"id": "net", "row": row["row"]}),
        );
        assert_eq!(one["row"], row);
        lines(&one);
    }
    let model = client.call("list_network", json!({"id": "net", "kind": "model"}));
    assert!(
        rows(&model, "rows")
            .iter()
            .all(|row| row["kind"] == "model")
    );

    let made = client.call("list_session_files", json!({"id": "made"}));
    let paths: Vec<_> = rows(&made, "files")
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert!(
        paths.iter().any(|path| path.ends_with("dist/")),
        "{paths:?}"
    );
    let text = paths
        .iter()
        .find(|path| !path.ends_with('/') && Path::new(path).is_file())
        .unwrap();
    client.texts("read_text", json!({"path": text}));

    let mut seen = Vec::new();
    let mut offset = json!(0);
    while !offset.is_null() {
        let some = client.call("list_conversations", json!({"limit": 3, "offset": offset}));
        seen.extend(
            rows(&some, "conversations")
                .iter()
                .map(|one| one["id"].to_string()),
        );
        offset = some["nextOffset"].clone();
    }
    let all = client.call("list_conversations", json!({"since": "30d"}));
    assert_eq!(all["count"], seen.len());
    let grok = client.call("list_conversations", json!({"tool": "grok"}));
    assert!(
        rows(&grok, "conversations")
            .iter()
            .all(|one| one["tool"] == "grok")
    );

    let storage = client.call("get_storage", json!({}));
    assert!(rows(&storage, "entries").len() > 2 && storage["measuredAt"].is_string());
    let codex = client.call("get_storage", json!({"tool": "codex"}));
    assert_eq!(codex["measuredAt"], storage["measuredAt"]);
}

#[test]
fn only_paths_that_were_handed_over_can_be_read() {
    let home = Home::new();
    talk(&home, "long-talk", 400);
    let mut client = Client::connect(&home);
    let all = client.call("list_memories", json!({"tool": "claude-code"}));
    let known = PathBuf::from(all["files"][0]["path"].as_str().unwrap());
    let folder = known.parent().unwrap();
    let notes = folder.join("notes.md");
    fs::write(&notes, "password=hunter2 \u{1b}[2J\n").unwrap();
    let secret = folder.join("../secret.md");
    fs::write(&secret, "outside").unwrap();
    symlink("../secret.md", folder.join("link.md")).unwrap();

    let read = |path: &Path| json!({"path": path});
    // 一覧に出してから読める。
    client.refusal("read_text", read(&notes));
    client.call("list_memories", json!({}));
    let shown = client.texts("read_text", read(&notes));
    assert_eq!(shown[1], "password=***  [2J\n");
    let conversation = client.call("get_conversation", json!({"id": "long-talk"}));
    let settings = config(&home).join("settings.json");
    let hosts = PathBuf::from("/etc/hosts");
    for outside in [
        &secret,
        &folder.join("link.md"),
        &settings,
        &hosts,
        &folder.join("../secret.md"),
    ] {
        client.refusal("read_text", read(outside));
    }
    // 渡した後に、別の場所へのリンクに替えられた。
    fs::remove_file(&notes).unwrap();
    symlink("../secret.md", &notes).unwrap();
    client.refusal("read_text", read(&notes));

    // 書き出したものは、続きをたどれば全部読める。
    let path = conversation["file"]["path"].clone();
    let (mut whole, mut at) = (String::new(), json!({}));
    while !at.is_null() {
        at["path"] = path.clone();
        let part = client.texts("read_text", at);
        assert!(part[1].chars().count() <= 20_000);
        whole += &part[1];
        at = serde_json::from_str::<Value>(&part[0]).unwrap()["next"].clone();
    }
    assert!(whole.chars().count() > 20_000);
    assert_eq!(whole, fs::read_to_string(path.as_str().unwrap()).unwrap());
}

#[test]
fn contents_are_withheld_when_the_user_says_so() {
    let home = Home::new();
    talk(&home, "long-talk", 2);
    scenario::traffic(&home.world, 0);
    let mut client = Client::connect(&home);
    let open = client.call("get_context", json!({"id": "long-talk"}));

    // つないだままでも、次に呼ばれたときから効く。
    let settings = json!({"settings": {"shareContents": false}});
    fs::write(config(&home).join("settings.json"), settings.to_string()).unwrap();
    let context = client.call("get_context", json!({"id": "long-talk"}));
    assert_eq!(rows(&context, "parts").len(), rows(&open, "parts").len());
    for (name, asked) in [
        ("get_context", json!({"id": "long-talk"})),
        ("get_conversation", json!({"id": "long-talk"})),
        ("list_network", json!({"id": "net"})),
        ("list_memories", json!({})),
    ] {
        let answer = client.call(name, asked);
        assert!(
            answer["withheld"].is_string() && answer["file"].is_null(),
            "{answer}"
        );
        assert!(!answer.to_string().contains("\"what\""), "{answer}");
        assert!(answer["files"].is_null() || answer["files"][0]["path"].is_null());
    }
    let sessions = client.call("list_sessions", json!({"all": true}));
    assert!(
        rows(&sessions, "sessions")
            .iter()
            .all(|one| one["doing"].is_null())
    );
    let refused = client.refusal("read_text", json!({"path": open["file"]["path"]}));
    assert!(refused.contains("turned off"), "{refused}");

    // 設定が壊れて読めないときは、渡さない側にする。
    let context = |client: &mut Client| client.call("get_context", json!({"id": "long-talk"}));
    let settings = config(&home).join("settings.json");
    fs::write(&settings, r#"{"settings":{"shareContents":true}}"#).unwrap();
    assert!(context(&mut client)["file"].is_object());
    fs::write(&settings, "{broken").unwrap();
    assert!(context(&mut client)["file"].is_null());
}

/// すべてのファイルの場所と中身。設定と鍵のファイルは除く。
fn everything(folder: &Path, config: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path == config {
                continue;
            }
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() {
                found.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// どの道具を呼んでも、会話、メモリ、フォルダは変わらない。
#[test]
fn nothing_but_a_color_is_changed() {
    let home = Home::new();
    scenario::traffic(&home.world, 0);
    let mut client = Client::connect(&home);
    let before = everything(&home.world.root, &client.config);
    let tools = client.ask("tools/list", json!({}));
    for tool in rows(&tools, "tools") {
        let name = tool["name"].as_str().unwrap();
        let asked = match name {
            "open_session" => continue,
            "get_network_contents" => {
                let rows = client.call("list_network", json!({"id": "net"}));
                json!({"id": "net", "row": rows["rows"][0]["row"]})
            }
            "read_text" => json!({"path": "/etc/hosts"}),
            "set_session_color" => json!({"id": "net", "color": "red"}),
            _ if tool["inputSchema"]["required"].is_array() => json!({"id": "net"}),
            _ => json!({}),
        };
        client.ask("tools/call", json!({"name": name, "arguments": asked}));
    }
    assert_eq!(everything(&home.world.root, &client.config), before);
    let marked = client.call("list_sessions", json!({"all": true}));
    let marked: Vec<_> = rows(&marked, "sessions")
        .iter()
        .filter(|one| one["color"] == "red")
        .collect();
    assert_eq!(marked.len(), 1);
    client.call("set_session_color", json!({"id": "net", "color": "none"}));
}

#[test]
fn a_mistake_is_explained() {
    let home = Home::new();
    let mut client = Client::connect(&home);
    let refused = client.refusal("list_sessions", json!({"projct": "web"}));
    assert!(refused.contains("projct"), "{refused}");
    let refused = client.refusal("list_sessions", json!({"tool": "claude"}));
    assert!(refused.contains("claude-code"), "{refused}");
    let refused = client.refusal("list_conversations", json!({"since": "yesterday"}));
    assert!(refused.contains("7d"), "{refused}");
    client.refusal("get_context", json!({"id": "none"}));
    client.refusal("get_context", json!({"id": "claude-code:"}));
    client.refusal("delete_session", json!({"id": "none"}));
}

/// 接続の手順がない、2026-07-28 の版。
#[test]
fn agents_without_a_handshake_are_answered() {
    let home = Home::new();
    let mut client = Client::start(&home);
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                      "io.modelcontextprotocol/clientCapabilities": {}});
    let found = client.ask("server/discover", json!({"_meta": meta}));
    assert!(rows(&found, "supportedVersions").contains(&json!("2026-07-28")));
    let call = json!({"_meta": meta, "name": "list_sessions", "arguments": {}});
    let answer = client.ask("tools/call", call);
    assert!(
        answer["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("takenAt")
    );
}

/// specs/Handout.tla の NothingIsLeft と LeftoversGo。
#[test]
fn no_file_is_left_behind() {
    let home = Home::new();
    talk(&home, "long-talk", 2);
    let write = |client: &mut Client| {
        client.call("get_context", json!({"id": "long-talk"}));
        assert!(!client.folders().is_empty());
    };
    // 頼まれて止まるときは、自分で消す。
    let mut asked = Client::connect(&home);
    write(&mut asked);
    let id = asked.server.id().to_string();
    let stopped = Command::new("/bin/kill").args(["-TERM", &id]).status();
    assert!(stopped.unwrap().success());
    asked.server.wait().unwrap();
    assert!(asked.folders().is_empty());

    // 強制的に止められたものは、次に始まったものが消す。動いているものには触れない。
    let mut living = Client::connect(&home);
    write(&mut living);
    let mut killed = Client::connect(&home);
    write(&mut killed);
    killed.server.kill().unwrap();
    killed.server.wait().unwrap();
    assert_eq!(living.folders().len(), 2);
    let next = Client::connect(&home);
    assert_eq!(next.folders().len(), 1);
    write(&mut living);

    // 何も頼まずに閉じても、失敗にしない。
    let mut idle = Client::start(&home);
    idle.leave();
}
