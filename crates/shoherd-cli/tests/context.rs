//! `shoherd context` を、作り物のホームで動かす。実際の会話ログは読まない。

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

const ID: &str = "00000000-0000-0000-0000-0000000000a1";
/// 出力に出てはいけない文。
const HIDDEN: [&str; 5] = [
    "PRIVATE-PROMPT",
    "PRIVATE-ARGUMENT",
    "PRIVATE-RESULT",
    "sk-ant-api03-PRIVATEKEY",
    "/private/place",
];

fn write(path: &Path, rows: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let lines: String = rows.iter().map(|row| format!("{row}\n")).collect();
    fs::write(path, lines).unwrap();
}

fn claude(home: &Path, id: &str) {
    let time = "2026-12-24T01:00:00.000Z";
    let row = |uuid: &str, parent: Option<&str>, mut row: Value| {
        row["uuid"] = json!(uuid);
        row["parentUuid"] = json!(parent);
        row["sessionId"] = json!(id);
        row["timestamp"] = json!(time);
        row["cwd"] = json!("/private/place");
        row
    };
    let prompt = "PRIVATE-PROMPT sk-ant-api03-PRIVATEKEY";
    let call = json!({"type": "tool_use", "id": "t", "name": "Bash",
        "input": {"command": "PRIVATE-ARGUMENT /private/place"}});
    let result = json!({"type": "tool_result", "tool_use_id": "t", "content": "PRIVATE-RESULT"});
    let rows = [
        row(
            "1",
            None,
            json!({"type": "user", "message": {"content": prompt}}),
        ),
        row(
            "2",
            Some("1"),
            json!({"type": "assistant", "message":
            {"id": "m", "usage": {"input_tokens": 1000}, "content": [call]}}),
        ),
        row(
            "3",
            Some("2"),
            json!({"type": "user", "message": {"content": [result]}}),
        ),
    ];
    write(
        &home.join(format!(".claude/projects/-private-place/{id}.jsonl")),
        &rows,
    );
}

fn codex(home: &Path, id: &str, meta: Value) {
    let mut meta = meta;
    meta["id"] = json!(id);
    let line = |kind: &str, payload: Value| json!({"type": kind, "timestamp": "2026-12-24T01:00:00.000Z", "payload": payload});
    let message = json!({"type": "message", "role": "user",
        "content": [{"type": "input_text", "text": "PRIVATE-PROMPT"}]});
    let tokens = json!({"type": "token_count", "info": {
        "last_token_usage": {"total_tokens": 900}, "model_context_window": 4000}});
    let rows = [
        line("session_meta", meta),
        line("response_item", message),
        line("event_msg", tokens),
    ];
    let name = format!(".codex/sessions/2026/12/24/rollout-2026-12-24T01-00-00-{id}.jsonl");
    write(&home.join(name), &rows);
}

fn grok(home: &Path, id: &str) {
    let folder = home.join(format!(".grok/sessions/place/{id}"));
    write(&folder.join("events.jsonl"), &[json!({})]);
    let row = json!({"type": "system", "content": "PRIVATE-PROMPT"});
    write(&folder.join("chat_history.jsonl"), &[row]);
}

fn agy(home: &Path, id: &str) {
    let path =
        format!(".gemini/antigravity-cli/brain/{id}/.system_generated/logs/transcript.jsonl");
    let step = json!({"step_index": 0, "type": "USER_INPUT", "content": "PRIVATE-PROMPT"});
    write(&home.join(path), &[step]);
}

fn opencode(home: &Path, id: &str) {
    let folder = home.join(".local/share/opencode");
    fs::create_dir_all(&folder).unwrap();
    let db = Connection::open(folder.join("opencode.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, time_updated INTEGER);
         CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
           seq INTEGER, time_created INTEGER, data TEXT);
         CREATE TABLE session_part (message_id TEXT, ordinal INTEGER, data TEXT);
         CREATE TABLE instruction_blob (hash TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE instruction_state (session_id TEXT PRIMARY KEY, current_values TEXT);",
    )
    .unwrap();
    db.execute("INSERT INTO session_v2 VALUES (?1, NULL, 1000)", [id])
        .unwrap();
    db.execute(
        "INSERT INTO session_v2 VALUES ('ses_child', ?1, 1000)",
        [id],
    )
    .unwrap();
    db.execute(
        "INSERT INTO session_message VALUES ('m', ?1, 'user', 1, 1000, ?2)",
        [id, r#"{"text":"PRIVATE-PROMPT"}"#],
    )
    .unwrap();
}

/// 終了コード、標準出力、標準エラーの JSON。
fn run(home: &Path, selector: &str) -> (i32, Value, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_shoherd"))
        .args(["context", "--session-id", selector, "--json"])
        .env_clear()
        .env("HOME", home)
        .output()
        .unwrap();
    let json = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        for hidden in HIDDEN {
            assert!(!text.contains(hidden), "{hidden}: {text}");
        }
        assert!(!text.contains(home.to_str().unwrap()), "{text}");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    };
    let code = output.status.code().unwrap();
    (code, json(&output.stdout), json(&output.stderr))
}

fn code_of(home: &TempDir, selector: &str) -> String {
    let (status, output, error) = run(home.path(), selector);
    assert_eq!((status, output), (1, Value::Null), "{selector}");
    error["error"]["code"].as_str().unwrap().to_owned()
}

#[test]
fn a_session_is_summarized_without_its_contents() {
    let home = tempfile::tempdir().unwrap();
    claude(home.path(), ID);
    let (status, report, _) = run(home.path(), ID);
    assert_eq!(status, 0);
    assert_eq!(report["harness"], "claude-code");
    assert_eq!(report["sessionId"], ID);
    assert_eq!(
        report["total"],
        json!({"tokens": 1000, "source": "recorded"})
    );
    assert_eq!(
        report["limit"],
        json!({"tokens": null, "source": "unavailable"})
    );
    assert_eq!(report["estimate"], "share-of-recorded-total");
    assert_eq!(report["tools"][0]["name"], "Bash");
    assert_eq!(report["tools"][0]["calls"], 1);
    let messages = &report["categories"][2];
    assert_eq!(messages["kind"], "messages");
    assert_eq!(messages["categories"][1]["kind"], "results");
}

#[test]
fn every_supported_tool_is_found_by_id() {
    let home = tempfile::tempdir().unwrap();
    let ids = ["a", "b", "c", "d"].map(|end| format!("{}{end}", &ID[..35]));
    codex(home.path(), &ids[0], json!({}));
    grok(home.path(), &ids[1]);
    agy(home.path(), &ids[2]);
    opencode(home.path(), &ids[3]);
    for (harness, id) in ["codex", "grok", "agy", "opencode"].iter().zip(&ids) {
        for selector in [id.clone(), format!("{harness}:{id}")] {
            let (status, report, error) = run(home.path(), &selector);
            assert_eq!(status, 0, "{selector}: {error}");
            assert_eq!(report["harness"], *harness);
            assert!(!report["categories"].as_array().unwrap().is_empty());
        }
    }
    let (_, codex, _) = run(home.path(), &ids[0]);
    assert_eq!(
        codex["limit"],
        json!({"tokens": 4000, "source": "recorded"})
    );
}

#[test]
fn a_missing_or_ambiguous_session_and_an_unknown_tool_are_reported() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(code_of(&home, ID), "session-not-found");
    // agy と Grok のサブエージェントは探すので、除くツールを名指しする。
    let (_, _, error) = run(home.path(), ID);
    assert_eq!(
        error["error"]["message"],
        "no session with this ID (Claude Code, Codex, and OpenCode subagents, compressed logs, \
         and tools turned off in the settings are not searched)"
    );

    claude(home.path(), ID);
    codex(home.path(), ID, json!({}));
    codex(home.path(), "child", json!({"thread_source": "subagent"}));
    opencode(home.path(), "ses_parent");
    for missing in [
        "child",
        "ses_child",
        "a1",
        "grok:00000000-0000-0000-0000-0000000000a1",
    ] {
        assert_eq!(code_of(&home, missing), "session-not-found", "{missing}");
    }
    let (_, _, error) = run(home.path(), ID);
    assert_eq!(error["error"]["code"], "session-ambiguous");
    assert_eq!(
        error["error"]["candidates"],
        json!([format!("claude-code:{ID}"), format!("codex:{ID}")])
    );
    assert_eq!(run(home.path(), &format!("codex:{ID}")).0, 0);

    assert_eq!(code_of(&home, "gemini:abc"), "unsupported-provider");
    for invalid in ["", "codex:", "../x", "a/b", "a b"] {
        assert_eq!(code_of(&home, invalid), "invalid-session-id", "{invalid}");
    }
}

#[test]
fn a_tool_turned_off_and_broken_data_are_reported() {
    let home = tempfile::tempdir().unwrap();
    let database = home.path().join(".local/share/opencode/opencode.db");
    fs::create_dir_all(database.parent().unwrap()).unwrap();
    fs::write(&database, "not a database".repeat(100)).unwrap();
    assert_eq!(code_of(&home, "opencode:ses_a"), "session-unreadable");

    codex(home.path(), ID, json!({}));
    let config = home.path().join(if cfg!(target_os = "macos") {
        "Library/Application Support/app.product.shoherd"
    } else {
        ".config/shoherd"
    });
    write(
        &config.join("settings.json"),
        &[json!({"settings": {"codex": false}})],
    );
    assert_eq!(code_of(&home, &format!("codex:{ID}")), "provider-disabled");
}

#[test]
fn json_has_to_be_asked_for() {
    let home = tempfile::tempdir().unwrap();
    claude(home.path(), ID);
    let output = Command::new(env!("CARGO_BIN_EXE_shoherd"))
        .args(["context", "--session-id", ID])
        .env_clear()
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--json"));
}

// 同じツールの同じ ID は、あいまいにせず、画面と同じく最後に書かれたほうを読む。
#[test]
fn of_two_logs_of_one_session_the_one_written_last_is_read() {
    let home = tempfile::tempdir().unwrap();
    claude(home.path(), ID);
    let projects = home.path().join(".claude/projects");
    let first = projects.join(format!("-private-place/{ID}.jsonl"));
    let second = projects.join(format!("-private-copy/{ID}.jsonl"));
    let text = fs::read_to_string(&first).unwrap();
    fs::create_dir_all(second.parent().unwrap()).unwrap();
    let longer = text.replace(r#""input_tokens":1000"#, r#""input_tokens":2000"#);
    assert_ne!(longer, text);
    fs::write(&second, longer).unwrap();

    let written_at = |path: &Path, seconds| {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    };
    // 見つける順に左右されないことを、新旧を入れ替えて確かめる。
    for (old, new, total) in [(&first, &second, 2000), (&second, &first, 1000)] {
        written_at(old, 1_000_000);
        written_at(new, 2_000_000);
        let (status, report, error) = run(home.path(), ID);
        assert_eq!(status, 0, "{error}");
        assert_eq!(report["total"]["tokens"], total);
    }
}
