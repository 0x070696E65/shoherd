//! 画面の確認に使う、ひととおりの状態がそろったデータ。

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{Value, json};
use shoherd_adapters::Moment;
use shoherd_core::{Counter, Flow, Kin, Route};

use crate::world::{MINUTE, World, ago, claude, codex, grok, now};

pub const CODEX: &str = "00000000-0000-0000-0000-000000000001";

/// 開いている間だけ読まれる DB がある。
pub struct Scenario {
    _t3: Connection,
    _agy: [Connection; 2],
}

pub fn build(world: &World) -> Scenario {
    running(world);
    finished(world);
    warnings(world);
    chatgpt(world);
    grok_session(world);
    storage(world);
    Scenario {
        _t3: t3(world),
        _agy: agy(world),
    }
}

fn log(world: &World, repo: &Path, id: &str) -> PathBuf {
    world.claude_log(repo, id)
}

fn bash(at: i64, command: &str) -> Value {
    claude::call(at, "Bash", &json!({"command": command}))
}

fn running(world: &World) {
    let started_at = now() - 20 * MINUTE;
    let web = world.repo("web-ui");
    world.append(&log(world, &web, "run"), &long_talk(&web), 0);
    world.run_claude(10, "run", started_at);
    world
        .fake
        .start(11, 10, now() - 5000, &["zsh", "-c", "pnpm test"]);

    world.fake.state().processes.get_mut(&11).unwrap().gpu = 34.0;

    // 同じ作業ツリーを変更している2つ。並びが作る速さで変わらないよう、時刻を1秒ずつ離す。
    let shared = world.repo("shared-lib");
    let cases = [
        (20, "c1", "型定義を整理", MINUTE + 1000),
        (21, "c2", "テストを追加", MINUTE + 2000),
    ];
    for (pid, id, title, changed) in cases {
        let lines = [
            claude::prompt(3 * MINUTE, &shared, id, title),
            claude::change(changed, &shared.join("src/index.ts"), "update"),
        ];
        world.append(&log(world, &shared, id), &lines, 0);
        world.run_claude(pid, id, started_at);
    }
}

/// 2回圧縮された、進行中の会話。
fn long_talk(web: &Path) -> Vec<Value> {
    let started = claude::prompt(90 * MINUTE, web, "run", "一覧を作って");
    let first = claude::compacted(60 * MINUTE, "一覧の表示を作り始めた。");
    let second = claude::compacted(
        10 * MINUTE,
        "一覧の表示が終わった。\n残りは並べ替え。金額の丸めは既存の関数を使う。",
    );
    let long = "src/list.ts の行\n".repeat(500);
    let read = json!({"file_path": web.join("src/list.ts")});
    let tools = [("Bash", "コマンドを動かす"), ("Read", "ファイルを読む")];
    let mut lines = vec![started];
    lines.extend(first);
    lines.extend(second);
    lines.extend([
        claude::snapshot(9 * MINUTE, "あなたは開発を手伝うエージェントです。", &tools),
        claude::instructions(9 * MINUTE, &web.join("CLAUDE.md"), "- 変更したら確認する"),
        claude::note(9 * MINUTE, "skill_listing", "- review: 差分を読む"),
        claude::prompt(6 * MINUTE, web, "run", "一覧の並べ替えを直して"),
        claude::note(6 * MINUTE, "date_change", "日付が変わりました"),
        claude::note(6 * MINUTE, "todo_reminder", "残りの作業を確かめる"),
        claude::title("一覧の並べ替えを修正"),
    ]);
    lines.extend(claude::called(MINUTE, "read", "Read", &read, &long));
    lines.push(bash(5000, "pnpm test --token abc123"));
    claude::chain(lines)
}

fn finished(world: &World) {
    let started_at = now() - 60 * MINUTE;
    let api = world.repo("api-server");
    let cases: [(u32, &str, &str, Value); 4] = [
        (
            30,
            "done",
            "ログイン API を追加",
            claude::reply(8 * MINUTE, "ログイン API を追加しました。"),
        ),
        (
            31,
            "wait",
            "DB の移行方針",
            claude::reply(9 * MINUTE, "既存のデータも移しますか？"),
        ),
        (
            32,
            "stop",
            "ログ出力を整理",
            claude::interrupted(15 * MINUTE),
        ),
        (
            33,
            "limit",
            "ドキュメントを翻訳",
            claude::limited(
                12 * MINUTE,
                "You've hit your session limit · resets 11pm (Asia/Tokyo)",
            ),
        ),
    ];
    for (pid, id, title, end) in cases {
        let lines = [claude::prompt(20 * MINUTE, &api, id, title), end];
        world.append(&log(world, &api, id), &lines, 8 * MINUTE);
        world.run_claude(pid, id, started_at);
    }
}

fn grok_session(world: &World) {
    let api = world.repo("api-server");
    let (title, text) = ("テストの重複を整理", "重複を3件まとめました。");
    grok::finished(world, &api, "grok", 25 * MINUTE, title, text);
}

fn warnings(world: &World) {
    let started_at = now() - 60 * MINUTE;
    let batch = world.repo("batch");
    let lines = [
        claude::prompt(30 * MINUTE, &batch, "stall", "夜間処理を高速化"),
        bash(12 * MINUTE, "cargo test --workspace"),
    ];
    world.append(&log(world, &batch, "stall"), &lines, 12 * MINUTE);
    world.run_claude(40, "stall", started_at);

    let lines = [
        claude::prompt(30 * MINUTE, &batch, "orphan", "開発サーバーを確認"),
        claude::interrupted(5 * MINUTE),
    ];
    world.append(&log(world, &batch, "orphan"), &lines, 5 * MINUTE);
    world.run_claude(41, "orphan", started_at);
    world
        .fake
        .start(42, 41, now() - 20 * MINUTE, &["node", "server.js"]);

    let lines = [
        claude::prompt(50 * MINUTE, &batch, "broken", "依存を更新"),
        bash(40 * MINUTE, "pnpm update"),
    ];
    world.append(&log(world, &batch, "broken"), &lines, 40 * MINUTE);
}

fn chatgpt(world: &World) {
    let repo = world.repo("search-api");
    // 一覧には出ない、古い会話。同じディレクトリで、アプリから動かした。
    let old = AGY.replace("a9", "a8");
    let folder = world.root.join("gemini/antigravity");
    crate::world::agy::finished(world, &folder, &repo, &old, 3 * 24 * 60 * MINUTE, "");
    let at = 4 * MINUTE;
    let mut lines = codex::start(at, CODEX, &repo, "Codex Desktop", "検索の結果を絞り込む");
    let sealed = json!({"type": "compaction", "encrypted_content": "x".repeat(600)});
    lines.insert(
        1,
        json!({"type": "compacted", "timestamp": ago(at),
        "payload": {"message": "", "replacement_history": [sealed]}}),
    );
    lines.push(json!({"type": "event_msg", "timestamp": ago(MINUTE), "payload": {"type": "token_count",
        "info": {"last_token_usage": {"total_tokens": 83_120}, "model_context_window": 272_000},
        "rate_limits": {
            "primary": {"used_percent": 82.0, "window_minutes": 300, "resets_at": (now() + 60 * MINUTE) / 1000},
            "secondary": {"used_percent": 20.0, "window_minutes": 10_080, "resets_at": (now() + 6000 * MINUTE) / 1000}}}}));
    lines.push(codex::complete(MINUTE, "絞り込みを追加しました。"));
    world.append(&world.codex_log(CODEX), &lines, MINUTE);
    let app = "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT";
    world.fake.start(50, 1, now() - 60 * MINUTE, &[app]);
    world
        .fake
        .start(51, 50, now() - 60 * MINUTE, &["codex", "app-server"]);
}

fn storage(world: &World) {
    let repo = world.repo("web-ui");
    let root = &world.root;
    let apps = ["photo-app", "map-app"].map(|name| world.git(name));
    for (path, count) in [
        (apps[0].join("node_modules"), 4),
        (apps[0].join("dist"), 3),
        (apps[0].join("results"), 2),
        (apps[1].join("node_modules"), 2),
        (apps[1].join("dist"), 1),
    ] {
        world.folder(&path, count);
    }
    // 中にさらにフォルダがあるもの。
    let dist = apps[0].join("dist");
    world.write(&dist.join("assets/fonts/a.woff2"), &"x".repeat(50_000), 0);
    world.write(&dist.join("index.html"), "<p>a</p>", 0);
    let title = "調査結果をまとめて";
    let mut lines = vec![
        claude::prompt(90 * MINUTE, &repo, "files", title),
        claude::title(title),
    ];
    // フォルダは今できたので、今も動いていたコマンドが作ったことになる。
    for cwd in &apps {
        lines.extend(claude::command(30 * MINUTE, 0, cwd));
    }
    lines.push(claude::reply(0, "まとめました。"));
    world.append(&log(world, &repo, "files"), &lines, 70 * MINUTE);

    let project = log(world, &repo, "run").with_file_name("memory");
    for (name, size) in [("MEMORY.md", 1200), ("style.md", 5400)] {
        world.write(&project.join(name), &"x".repeat(size), 30 * MINUTE);
    }
    let shared = root.join("codex/memories/MEMORY.md");
    world.write(&shared, &"x".repeat(9000), 30 * MINUTE);
    let grok = root.join("grok/memory-v2/global/topics/reply.md");
    world.write(&grok, &"x".repeat(700), 30 * MINUTE);
    world.opencode_history(&repo, "ses_1", None, "変更をレビューして");
    let claude = shoherd_adapters::claude_desktop_home(&root.join("work"));
    for (name, size) in [
        ("vm_bundles/disk.img", 900_000),
        ("Code Cache/a", 30_000),
        ("GPUCache/a", 20_000),
    ] {
        world.write(&claude.join(name), &"x".repeat(size), 30 * MINUTE);
    }
    for (name, size) in [("state_5.sqlite", 60_000), ("state_5.sqlite-wal", 4000)] {
        world.write(&root.join("codex").join(name), &"x".repeat(size), MINUTE);
    }
}

/// agy の会話の ID は、必ずこの形になる。
pub const AGY: &str = "00000000-0000-0000-0000-0000000000a9";

/// コマンドの承認を待っている agy。
fn agy(world: &World) -> [Connection; 2] {
    let repo = world.repo("search-api");
    let app = world.root.join("gemini/antigravity-cli");
    let log = app.join(format!(
        "brain/{AGY}/.system_generated/logs/transcript.jsonl"
    ));
    let calls = json!([{"name": "run_command", "args": {"CommandLine": "\"cargo bench\""}}]);
    let prompt = "<USER_REQUEST>\n検索の速さを測って\n</USER_REQUEST>";
    let lines = [
        json!({"step_index": 0, "type": "USER_INPUT", "status": "DONE",
               "created_at": ago(3 * MINUTE), "content": prompt}),
        json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE",
               "created_at": ago(2 * MINUTE), "tool_calls": calls}),
    ];
    world.append(&log, &lines, 2 * MINUTE);
    world.fake.start(70, 1, now() - 10 * MINUTE, &["agy"]);
    if let Some(process) = world.fake.state().processes.get_mut(&70) {
        process.conversations = vec![AGY.into()];
    }

    std::fs::create_dir_all(app.join("conversations")).unwrap();
    let open = |name: &str| Connection::open(app.join(name)).unwrap();
    let list = open("conversation_summaries.db");
    list.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE conversation_summaries (conversation_id, title, workspace_uris, status,
           not_fully_idle, parent_conversation_id, nesting_depth, app_data_dir, project_id);",
    )
    .unwrap();
    list.execute(
        "INSERT INTO conversation_summaries VALUES
           (?, '検索の速さを計測', ?, 'CASCADE_RUN_STATUS_RUNNING', 1, '', 0, 'antigravity-cli', '')",
        [
            AGY.to_owned(),
            json!([format!("file://{}", repo.display())]).to_string(),
        ],
    )
    .unwrap();
    let steps = open(&format!("conversations/{AGY}.db"));
    steps
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE steps (idx, status);
             INSERT INTO steps VALUES (0, 3), (1, 9);
             CREATE TABLE gen_metadata (idx, data);",
        )
        .unwrap();
    let request = crate::world::agy::request(prompt, 1);
    steps
        .execute("INSERT INTO gen_metadata VALUES (0, ?)", [request])
        .unwrap();
    [list, steps]
}

fn t3(world: &World) -> Connection {
    let worktree = world.root.join("t3/worktrees/web-ui/fix-login");
    world.write(&worktree.join("README.md"), &"x".repeat(20_000), MINUTE);
    let link = world.root.join("work/web-ui/.git/worktrees/fix-login");
    let link = format!("gitdir: {}\n", link.display());
    world.write(&worktree.join(".git"), &link, MINUTE);
    let lines = [
        claude::prompt(7 * MINUTE, &worktree, "t3", "ログイン画面を直して"),
        claude::call(
            2 * MINUTE,
            "Read",
            &json!({"file_path": worktree.join("README.md")}),
        ),
    ];
    world.append(&log(world, &worktree, "t3"), &lines, 0);
    world.run_claude(60, "t3", now() - 30 * MINUTE);

    let dir = world.root.join("t3/userdata");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("environment-id"), "env-1\n").unwrap();
    let db = Connection::open(dir.join("statev2.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE orchestration_v2_projection_provider_threads (thread_id, updated_at, payload_json);
         CREATE TABLE orchestration_v2_projection_threads (thread_id, title, payload_json);
         CREATE TABLE orchestration_v2_projection_subagents (thread_id, status, started_at, payload_json);
         INSERT INTO orchestration_v2_projection_provider_threads VALUES ('t', '1', '{\"nativeThreadRef\":{\"nativeId\":\"t3\"}}');",
    )
    .unwrap();
    db.execute(
        "INSERT INTO orchestration_v2_projection_threads VALUES ('t', 'ログイン画面の修正', ?)",
        [json!({"worktreePath": worktree}).to_string()],
    )
    .unwrap();
    for status in ["completed", "running", "running"] {
        db.execute(
            "INSERT INTO orchestration_v2_projection_subagents VALUES ('t', ?, ?, '{}')",
            [status.to_owned(), ago(5 * MINUTE)],
        )
        .unwrap();
    }
    db
}

/// ひととおりの種類の通信をした、進行中の会話。始めの2つは、測り始める前のもの。
///
/// `past` は、さらにその前にしたモデルへの依頼の数。
pub fn traffic(world: &World, past: i64) {
    const SECOND: i64 = 1000;
    let repo = world.repo("net");
    let servers =
        json!({"mcpServers": {"docs": {"type": "http", "url": "https://mcp.example.com/mcp"}}});
    world.write(&repo.join(".mcp.json"), &servers.to_string(), 0);
    let tool = |at: i64, end: i64, id: &str, name: &str, input: Value| {
        let [call, _] = claude::called(at, id, name, &input, "");
        let [_, result] = claude::called(end, id, name, &input, "結果");
        [call, result]
    };
    let start = (200 + past * 10) * SECOND;
    let mut lines = vec![claude::prompt(start, &repo, "net", "通信を確かめて")];
    for number in (1..=past).rev() {
        let at = (190 + number * 10) * SECOND;
        lines.extend(claude::asked(at, at - 5 * SECOND, &format!("p{number}")));
    }
    lines.extend(claude::asked(190 * SECOND, 180 * SECOND, "r0"));
    let search = json!({"query": "計測の方法"});
    lines.extend(tool(180 * SECOND, 175 * SECOND, "t0", "WebSearch", search));
    lines.extend(claude::asked(50 * SECOND, 41 * SECOND, "r1"));
    let question = json!({"query": "設定"});
    lines.extend(tool(
        40 * SECOND,
        39 * SECOND,
        "t1",
        "mcp__docs__search",
        question,
    ));
    lines.extend(claude::busy(37 * SECOND, 36 * SECOND));
    let page = json!({"url": "https://www.example.org/guide?token=abc123"});
    lines.extend(tool(30 * SECOND, 28 * SECOND, "t2", "WebFetch", page));
    let push = json!({"command": "git push origin main"});
    lines.extend(tool(26 * SECOND, 22 * SECOND, "t3", "Bash", push));
    let [asked, _] = claude::asked(9 * SECOND, 0, "r2");
    lines.push(asked);
    world.append(&log(world, &repo, "net"), &claude::chain(lines), 0);
    world.run_claude(90, "net", now() - 10 * MINUTE);

    let mut state = world.fake.state();
    let hosts = [
        ("api.anthropic.com", MODEL),
        ("mcp.example.com", "192.0.2.20"),
        ("www.example.org", "192.0.2.30"),
        ("github.com", "192.0.2.40"),
        ("http-intake.logs.us5.datadoghq.com", "192.0.2.50"),
        ("index.crates.io", "192.0.2.60"),
    ];
    let hosts = hosts.map(|(name, address)| (name.to_owned(), address.parse().unwrap()));
    state.hosts.extend(hosts);
    let push = [
        (91, "git-remote-https", 25_500),
        (92, "zsh", 26_000),
        CLAUDE,
    ];
    state.traffic.extend([
        moment(50, &[CLAUDE], MODEL, 1, (92_000, 0)),
        moment(48, &[CLAUDE], MODEL, 1, (0, 6_000)),
        moment(44, &[CLAUDE], MODEL, 1, (400, 21_000)),
        moment(40, &[CLAUDE], "192.0.2.20", 2, (1200, 18_400)),
        moment(37, &[CLAUDE], MODEL, 1, (9_800, 1_100)),
        moment(30, &[CLAUDE], "192.0.2.30", 3, (900, 42_600)),
        moment(25, &push, "192.0.2.40", 4, (48_200, 5_100)),
        moment(18, &[CLAUDE], "192.0.2.50", 5, (21_500, 366)),
        moment(9, &[CLAUDE], MODEL, 1, (98_000, 2_000)),
    ]);
}

/// ファイルとフォルダを作った会話。
pub fn made(world: &World) {
    let repo = world.git("made");
    // 前からあるものが、この後のコマンドと同じ時刻にできたとみなされないようにする。
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let mut lines = vec![claude::prompt(MINUTE, &repo, "made", "資料を作って")];
    lines.extend(claude::command(0, 0, &repo));
    world.append(&log(world, &repo, "made"), &claude::chain(lines), 0);
    world.write(&repo.join("plan.md"), "# 計画\n", 0);
    world.folder(&repo.join("dist/images"), 2);
    world.write(&repo.join("dist/index.html"), "<p>資料</p>", 0);
    world.run_claude(95, "made", now() - 10 * MINUTE);
}

/// `traffic` の会話に、今始まった通信を1つ足す。
pub fn request(world: &World) {
    let mut state = world.fake.state();
    let one = moment(1, &[CLAUDE], "192.0.2.60", 6, (3000, 9000));
    state.traffic.push(one);
}

const MODEL: &str = "192.0.2.10";
/// プロセスの番号と名前、始まってからの時間
type Relative<'a> = (u32, &'a str, i64);
const CLAUDE: Relative = (90, "claude", 10 * MINUTE);

/// `ago` 秒前に、`kin` の始めのプロセスが送り、受け取った量。`line` は、手元のポートを分ける番号
fn moment(
    ago: i64,
    kin: &[Relative],
    address: &str,
    line: u16,
    (sent, received): (u64, u64),
) -> Moment {
    let (pid, name, _) = kin[0];
    let counter = Counter {
        route: Some(Route {
            protocol: "tcp4".into(),
            local: format!("192.0.2.1:{}", 50_000 + line),
            address: address.into(),
            port: "443".into(),
        }),
        interface: "en0".into(),
        sent,
        received,
        resent: 0,
        rtt: Some(12.6),
    };
    let family = kin.iter().map(|(pid, name, started)| Kin {
        pid: *pid,
        name: (*name).into(),
        started_at: Some(now() - started),
    });
    Moment {
        at: now() - ago * 1000,
        flows: vec![Flow {
            pid,
            name: name.into(),
            counter,
        }],
        kin: [(pid, family.collect())].into(),
        is_first: false,
    }
}
