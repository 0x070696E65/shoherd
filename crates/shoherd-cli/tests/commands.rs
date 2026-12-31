//! すべてのコマンドを、作り物のホームで動かす。
//!
//! 開く操作は、画面のある PC では本当に何かが開くので、開けないときだけを確かめる。

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use shoherd_e2e::scenario::{self, Scenario};
use shoherd_e2e::world::{MINUTE, World, claude};
use tempfile::TempDir;

/// 画面と同じ匿名のデータがあるホーム。
struct Home {
    world: World,
    path: PathBuf,
    _open: Scenario,
    _dir: TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let world = World::new(dir.path()).unwrap();
        let open = scenario::build(&world);
        let path = world.root.join("work");
        for name in ["claude", "codex", "gemini", "grok", "t3"] {
            symlink(world.root.join(name), path.join(format!(".{name}"))).unwrap();
        }
        fs::create_dir_all(path.join(".local/share")).unwrap();
        symlink(
            world.root.join("opencode"),
            path.join(".local/share/opencode"),
        )
        .unwrap();
        Self {
            world,
            path,
            _open: open,
            _dir: dir,
        }
    }

    fn run(&self, args: &[&str]) -> Ran {
        let output = Command::new(env!("CARGO_BIN_EXE_shoherd"))
            .args(args)
            .env_clear()
            .env("HOME", &self.path)
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        let ran = Ran {
            code: output.status.code().unwrap(),
            out: text(output.stdout),
            err: text(output.stderr),
        };
        for text in [&ran.out, &ran.err] {
            let is_odd = |one: char| one.is_control() && one != '\n' && one != '\t';
            assert!(!text.contains(is_odd), "{args:?}: {text:?}");
        }
        ran
    }

    fn text(&self, args: &[&str]) -> String {
        let ran = self.run(args);
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.err);
        ran.out
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.text(&[args, &["--json"]].concat())).unwrap()
    }

    /// 失敗したときの、JSON の `code`。
    fn failure(&self, args: &[&str]) -> String {
        let ran = self.run(&[args, &["--json"]].concat());
        assert_eq!((ran.code, ran.out.as_str()), (1, ""), "{args:?}");
        let error: Value = serde_json::from_str(&ran.err).unwrap();
        assert!(error["error"]["message"].as_str().unwrap().len() > 5);
        error["error"]["code"].as_str().unwrap().to_owned()
    }
}

fn list<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value[key].as_array().unwrap()
}

fn texts<'a>(value: &'a Value, key: &str, name: &str) -> Vec<&'a str> {
    let rows = list(value, key).iter();
    rows.map(|row| row[name].as_str().unwrap_or_default())
        .collect()
}

#[test]
fn a_listed_session_can_be_picked_by_the_id_shown() {
    let home = Home::new();
    let all = home.json(&["sessions"]);
    assert!(list(&all, "sessions").len() > 5);
    let shown = home.text(&["sessions"]);
    let ids: Vec<_> = shown
        .split("\n\n")
        .skip(1)
        .filter_map(|session| session.trim_end().lines().last())
        .map(str::trim)
        .collect();
    assert_eq!(ids.len(), list(&all, "sessions").len());
    let full: BTreeSet<_> = texts(&all, "sessions", "id").into_iter().collect();
    let picked = ids.iter().map(|id| home.json(&["session", id]));
    let picked: BTreeSet<_> = picked
        .map(|session| session["id"].as_str().unwrap().to_owned())
        .collect();
    assert!(picked.iter().map(String::as_str).eq(full.iter().copied()));

    // 縮めた ID が決まらないときは、候補を出す。
    assert_eq!(home.failure(&["session", "claude-code:"]), "ambiguous");
    assert_eq!(home.failure(&["session", "none"]), "not-found");
    assert_eq!(home.run(&["session"]).code, 2);
}

#[test]
fn sessions_can_be_narrowed_down() {
    let home = Home::new();
    let codex = home.json(&["sessions", "--tool", "codex"]);
    assert!(!list(&codex, "sessions").is_empty());
    assert!(
        texts(&codex, "sessions", "harness")
            .iter()
            .all(|one| *one == "codex")
    );

    let api = home.json(&["sessions", "--project", "api-server", "--limit", "1"]);
    assert_eq!(texts(&api, "sessions", "project"), ["api-server"]);
    assert!(api["count"].as_u64().unwrap() > 1);

    let recent = home.json(&["sessions", "--since", "20m"]);
    let count = |value: &Value| list(value, "sessions").len();
    assert!(count(&recent) < count(&home.json(&["sessions"])));

    let done = home.json(&["sessions", "--status", "completed"]);
    assert!(
        texts(&done, "sessions", "status")
            .iter()
            .all(|one| *one == "completed")
    );
    assert_eq!(home.run(&["sessions", "--status", "done"]).code, 2);
}

#[test]
fn a_session_can_be_excluded_included_and_labeled() {
    let home = Home::new();
    let count = || list(&home.json(&["sessions"]), "sessions").len();
    let before = count();
    let id = "claude-code:run";
    let done = home.json(&["exclude", "run"]);
    assert_eq!(done, json!({"ids": [id], "excluded": true}));
    assert_eq!(count(), before - 1);
    let all = home.json(&["sessions", "--all"]);
    assert_eq!(list(&all, "sessions").len(), before);

    // 一覧に出なくなったログのセッションも、監視に戻せる。
    let log = home.world.claude_log(&home.path.join("web-ui"), "run");
    fs::remove_file(&log).unwrap();
    assert_eq!(home.failure(&["session", "run"]), "not-found");
    home.json(&["include", "run"]);
    assert_eq!(home.failure(&["include", "run"]), "not-found");

    let id = "claude-code:files";
    assert_eq!(
        home.json(&["label", "files", "red"]),
        json!({"id": id, "color": "red"})
    );
    assert_eq!(home.json(&["session", "files"])["color"], "red");
    home.text(&["label", "files", "none"]);
    assert_eq!(home.json(&["session", "files"])["color"], Value::Null);
    assert_eq!(home.run(&["label", "files", "pink"]).code, 2);
    assert_eq!(home.run(&["label", "files"]).code, 2);
}

/// 秘密と制御文字を含む会話。
fn talk(home: &Home, id: &str, count: usize) {
    let repo = home.world.repo("web-ui");
    let mut lines = Vec::new();
    for number in 1..=count {
        let at = i64::try_from(count - number).unwrap() * MINUTE;
        let asked = format!("{number}番目の依頼\npassword=hunter2 \u{1b}[2J");
        lines.push(claude::prompt(at, &repo, id, &asked));
        lines.push(claude::reply(at, &format!("{number}番目の返事")));
    }
    let lines = claude::chain(lines);
    home.world
        .append(&home.world.claude_log(&repo, id), &lines, 0);
}

#[test]
fn a_conversation_is_read_from_its_end() {
    let home = Home::new();
    talk(&home, "long-talk", 15);
    let read = |args: &[&str]| home.json(&[&["history", "long-talk"], args].concat());
    let last = read(&[]);
    assert_eq!(last["count"], 30);
    assert_eq!(list(&last, "messages").len(), 20);
    assert_eq!(last["messages"][0]["number"], 11);
    assert_eq!(last["messages"][19]["text"], "15番目の返事");
    assert_eq!(last["messages"][19]["author"], "agent");

    let first = read(&["--before", "11"]);
    let numbers = list(&first, "messages").iter().map(|one| &one["number"]);
    assert!(numbers.eq(&(1..=10).map(Value::from).collect::<Vec<_>>()));
    assert_eq!(list(&read(&["--all"]), "messages").len(), 30);
    assert!(list(&read(&["--before", "1"]), "messages").is_empty());
    assert!(list(&read(&["--limit", "0"]), "messages").is_empty());

    let shown = home.run(&["history", "long-talk", "--limit", "2"]);
    assert!(shown.out.contains("15番目の依頼\npassword=*** "));
    assert!(!shown.out.contains("hunter2") && !shown.out.contains("14番目"));
    assert!(
        shown
            .err
            .contains("shoherd history claude-code:long-talk --before 29")
    );
    for text in [
        home.text(&["history", "long-talk", "--json"]),
        home.text(&["context", "long-talk", "--full"]),
        home.text(&["context", "long-talk", "--part", "messages", "--json"]),
        home.text(&["session", "long-talk", "--json"]),
        home.text(&["sessions"]),
    ] {
        assert!(!text.contains("hunter2"), "{text}");
    }
    assert_eq!(home.failure(&["history", "none"]), "not-found");
}

#[test]
fn every_tool_has_its_conversations() {
    let home = Home::new();
    let all = home.json(&["history", "--all"]);
    assert_eq!(all["count"], list(&all, "conversations").len());
    let tools: BTreeSet<_> = texts(&all, "conversations", "harness")
        .into_iter()
        .collect();
    let expected = ["agy", "claude-code", "codex", "grok", "opencode"];
    assert_eq!(tools.into_iter().collect::<Vec<_>>(), expected);
    for id in texts(&all, "conversations", "id") {
        let one = home.json(&["history", id]);
        assert_eq!(one["conversation"]["id"], id);
    }
    let codex = home.json(&["history", "--tool", "codex", "--limit", "1"]);
    assert_eq!(texts(&codex, "conversations", "harness"), ["codex"]);
    let none = home.json(&["history", "--project", "no-such-folder"]);
    assert_eq!(none, json!({"conversations": [], "count": 0}));
}

#[test]
fn the_context_of_a_session_and_an_old_conversation_can_be_read() {
    let home = Home::new();
    talk(&home, "long-talk", 3);
    let report = home.json(&["context", "long-talk"]);
    // `--session-id` と同じ項目。
    assert_eq!(report["schemaVersion"], 1);
    assert_eq!(report["sessionId"], "long-talk");
    let whole = home.json(&["context", "--session-id", "long-talk"]);
    assert_eq!(report["categories"], whole["categories"]);

    let part = home.json(&["context", "long-talk", "--part", "remarks"]);
    assert_eq!(part["part"]["kind"], "remarks");
    let summary = home.failure(&["context", "long-talk", "--part", "summary"]);
    assert_eq!(summary, "not-found");
    let full = home.text(&["context", "long-talk", "--full"]);
    assert!(full.contains("3番目の返事"));
    assert!(!home.text(&["context", "long-talk"]).contains("番目の返事"));

    // 24時間より前の会話は、セッションの一覧にない。
    let log = home.world.claude_log(&home.path.join("web-ui"), "old");
    let old = 3 * 24 * 60 * MINUTE;
    let repo = home.world.repo("web-ui");
    let lines = [claude::prompt(old, &repo, "old", "前の依頼")];
    home.world.append(&log, &lines, old);
    assert_eq!(home.failure(&["session", "old"]), "not-found");
    assert_eq!(home.json(&["context", "old"])["sessionId"], "old");
    assert_eq!(home.failure(&["context", "none"]), "not-found");
    assert_eq!(home.run(&["context"]).code, 2);
}

#[test]
fn traffic_can_be_paged_and_opened() {
    let home = Home::new();
    scenario::traffic(&home.world, 0);
    let all = home.json(&["network", "net"]);
    let rows = list(&all, "rows");
    assert!(rows.len() > 3 && all["more"] == false);

    let first = home.json(&["network", "net", "--limit", "2"]);
    assert_eq!(list(&first, "rows")[..], rows[..2]);
    assert_eq!(first["more"], true);
    let id = rows[1]["id"].as_str().unwrap();
    let next = home.json(&["network", "net", "--limit", "1", "--before", id]);
    assert_eq!(list(&next, "rows")[..], rows[2..3]);

    let kind = rows[0]["action"]["kind"].as_str().unwrap();
    let same = home.json(&["network", "net", "--kind", kind]);
    let kinds = list(&same, "rows").iter().map(|row| &row["action"]["kind"]);
    assert!(kinds.into_iter().all(|one| one == kind));
    for row in rows {
        let row = row["id"].as_str().unwrap();
        let one = home.json(&["network", "net", "--row", row]);
        assert_eq!(one["row"]["id"], row);
        home.text(&["network", "net", "--row", row]);
    }
    let missing = home.failure(&["network", "net", "--row", "none"]);
    assert_eq!(missing, "not-found");
}

#[test]
fn files_made_by_a_session_can_be_listed() {
    let home = Home::new();
    scenario::made(&home.world);
    let made = home.json(&["files", "made"]);
    assert_eq!(made["count"], list(&made, "parts").len());
    let names = texts(&made, "parts", "name");
    let dist = names.iter().find(|name| name.ends_with("dist/")).unwrap();
    for given in ["dist", "dist/", dist] {
        let inside = home.json(&["files", "made", given]);
        assert!(
            texts(&inside, "parts", "name").contains(&"index.html"),
            "{inside}"
        );
    }
    // セッションが作っていない場所は、中を見せない。
    for outside in ["/", "..", "dist/../..", "~"] {
        let refused = home.failure(&["files", "made", outside]);
        assert_eq!(refused, "not-found", "{outside}");
    }
}

#[test]
fn memory_is_read_only_inside_its_folder() {
    let home = Home::new();
    let all = home.json(&["memory"]);
    assert!(list(&all, "entries").len() > 2);
    let claude = home.json(&["memory", "--tool", "claude-code"]);
    assert_eq!(claude["count"], 1);
    let folder = PathBuf::from(claude["entries"][0]["location"].as_str().unwrap());
    fs::write(
        folder.join("notes.md"),
        "token=abcdefghijklmnop \u{1b}[2J\n",
    )
    .unwrap();
    fs::write(folder.join("../secret.md"), "outside").unwrap();
    symlink("../secret.md", folder.join("link.md")).unwrap();

    let web = home.json(&["memory", "web-ui"]);
    assert!(texts(&web, "parts", "name").contains(&"notes.md"));
    let notes = home.text(&["memory", "web-ui", "notes.md"]);
    assert!(notes.starts_with("token=***"), "{notes}");
    let notes = home.json(&["memory", "~/web-ui", "notes.md"]);
    assert!(!notes.to_string().contains("abcdefghijklmnop"));
    for outside in ["../secret.md", "link.md", "/etc/hosts", "none.md", ""] {
        let refused = home.failure(&["memory", "web-ui", outside]);
        assert_eq!(refused, "not-found", "{outside}");
    }
    assert_eq!(home.failure(&["memory", "no-such-place"]), "not-found");
}

#[test]
fn storage_can_be_looked_into() {
    let home = Home::new();
    let all = home.json(&["storage"]);
    assert_eq!(all["count"], list(&all, "entries").len());
    let paths = texts(&all, "entries", "location");
    let dist = paths.iter().find(|path| path.ends_with("photo-app/dist"));
    let dist = dist.unwrap();
    let inside = home.json(&["storage", dist]);
    assert!(texts(&inside, "parts", "name").contains(&"index.html"));
    let deeper = home.json(&["storage", "photo-app/dist", "assets"]);
    assert_eq!(list(&deeper, "parts").len(), 1);
    assert_eq!(home.failure(&["storage", dist, "../.."]), "not-found");
    // 同じ名前のフォルダがいくつもあるときは、候補を出す。
    assert_eq!(home.failure(&["storage", "dist"]), "ambiguous");
}

/// 画面のない VPS では、開く代わりに、手で打つコマンドを示す。
#[cfg(target_os = "linux")]
#[test]
fn without_a_screen_the_place_and_the_command_are_shown() {
    let home = Home::new();
    let repo = home.world.repo("web-ui");
    let lines = [
        claude::prompt(20 * MINUTE, &repo, "ended", "直して"),
        claude::reply(19 * MINUTE, "直しました。"),
    ];
    let log = home.world.claude_log(&repo, "ended");
    home.world.append(&log, &lines, 19 * MINUTE);
    let session = home.json(&["session", "ended"]);
    assert_eq!(session["process"]["state"], "ended", "{session}");
    for args in [
        &["open", "ended"][..],
        &["open", "ended", "--with", "terminal"],
    ] {
        let ran = home.run(args);
        assert_eq!((ran.code, ran.out.as_str()), (1, ""));
        assert!(ran.err.contains("~/web-ui"), "{}", ran.err);
        assert!(ran.err.contains("claude --resume ended"), "{}", ran.err);
        assert_eq!(home.failure(args), "no-display");
    }
}
