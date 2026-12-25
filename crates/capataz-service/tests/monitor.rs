//! 匿名のログと固定のプロセス一覧で、監視全体を確かめる。

use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use capataz_adapters::{HarnessHomes, ProcessInfo, ProcessSource, ProcessTable};
use capataz_core::{
    Alert, AlertKind, Machine, Millis, Origin, ProcessState, Session, Snapshot, Status, Summary,
};
use capataz_service::{Monitor, Settings, Store};
use serde_json::{Value, json};

/// 2026-12-24T01:00:00Z
const START: Millis = 1_798_074_000_000;
const MINUTE: Millis = 60_000;

#[derive(Clone, Default)]
struct FakeProcesses(Arc<Mutex<Vec<ProcessInfo>>>);

impl ProcessSource for FakeProcesses {
    fn list(&mut self) -> Option<ProcessTable> {
        Some(ProcessTable::new(self.0.lock().unwrap().clone()))
    }

    fn machine(&self) -> Machine {
        Machine {
            cores: 10,
            memory: 32 << 30,
        }
    }
}

struct World {
    dir: tempfile::TempDir,
    processes: FakeProcesses,
    monitor: Monitor,
    store: Store,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let homes = HarnessHomes {
            claude: dir.path().join("claude"),
            codex: dir.path().join("codex"),
            t3: dir.path().join("t3"),
            cmux: dir.path().join("cmux"),
            gemini: dir.path().join("gemini"),
        };
        fs::create_dir_all(homes.claude.join("sessions")).unwrap();
        let processes = FakeProcesses::default();
        Self {
            monitor: Monitor::new(homes, Box::new(processes.clone()), 1),
            store: Store::open(&dir.path().join("config")),
            processes,
            dir,
        }
    }

    fn repo(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::create_dir_all(path.join(".git")).unwrap();
        path
    }

    fn append(&self, path: &Path, at: Millis, lines: &[Value]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
        touch(&file, at);
    }

    /// Claude Code のセッションを1つ動かし、ログのパスを返す。
    fn claude(&self, id: &str, pid: u32, cwd: &Path, lines: &[Value]) -> PathBuf {
        let path = self
            .dir
            .path()
            .join("claude/projects/-w")
            .join(format!("{id}.jsonl"));
        let mut first = user(0, "一覧を直して");
        first["cwd"] = json!(cwd);
        first["sessionId"] = json!(id);
        first["entrypoint"] = json!("cli");
        self.append(&path, START, &[first]);
        self.append(&path, START, lines);
        fs::write(
            self.dir.path().join(format!("claude/sessions/{pid}.json")),
            json!({"pid": pid, "sessionId": id, "startedAt": START, "status": "busy"}).to_string(),
        )
        .unwrap();
        self.processes.0.lock().unwrap().push(ProcessInfo {
            pid,
            parent: Some(1),
            group: Some(pid),
            started_at: START,
            name: "claude".into(),
            args: vec!["claude".into()],
            cpu: 5.0,
            memory: 1 << 20,
            ..ProcessInfo::default()
        });
        path
    }

    fn tick(&mut self, minutes: Millis) -> (Snapshot, Vec<Alert>) {
        self.monitor.tick(&self.store, START + minutes * MINUTE)
    }

    fn sessions(&mut self, minutes: Millis) -> Vec<Session> {
        self.tick(minutes).0.sessions
    }
}

fn touch(file: &File, at: Millis) {
    let time = UNIX_EPOCH + Duration::from_millis(at.try_into().unwrap());
    file.set_times(FileTimes::new().set_modified(time)).unwrap();
}

fn time(minute: u32) -> String {
    format!("2026-12-24T01:{minute:02}:00Z")
}

fn user(minute: u32, text: &str) -> Value {
    json!({"type": "user", "timestamp": time(minute), "message": {"role": "user", "content": text}})
}

fn edit(minute: u32, path: &Path) -> Value {
    json!({"type": "user", "timestamp": time(minute), "toolUseResult": {"filePath": path},
           "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t"}]}})
}

fn call(minute: u32, command: &str) -> Value {
    json!({"type": "assistant", "timestamp": time(minute), "message": {"id": "m", "stop_reason": "tool_use",
           "content": [{"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}}]}})
}

fn reply(minute: u32, text: &str) -> Value {
    json!({"type": "assistant", "timestamp": time(minute), "message": {"id": "end", "stop_reason": "end_turn",
           "content": [{"type": "text", "text": text}]}})
}

fn kinds(alerts: &[Alert]) -> Vec<AlertKind> {
    alerts.iter().map(|alert| alert.kind).collect()
}

#[test]
fn a_silent_tool_becomes_stalled_and_is_reported_once() {
    let mut world = World::new();
    let repo = world.repo("app");
    world.claude("s1", 10, &repo, &[call(0, "pnpm test --token abc")]);

    // 監視は2秒ごとに続く。間があくとスリープとみなされるため、1分以内に刻む。
    let mut alerts = Vec::new();
    let mut last = None;
    for minute in 0..=12 {
        let (snapshot, new) = world.tick(minute);
        alerts.extend(new);
        last = snapshot.sessions.into_iter().next();
    }
    let session = last.unwrap();
    assert_eq!(kinds(&alerts), [AlertKind::Stalled]);
    assert_eq!(session.status, Status::Stalled);
    assert_eq!(session.project, "app");
    assert_eq!(session.title.as_deref(), Some("一覧を直して"));
    assert_eq!(session.turn_started_at, Some(START));
    assert_eq!(session.process.pid, Some(10));
    let Summary::NoOutput {
        call: Some(tool),
        since,
    } = &session.summary
    else {
        panic!("{:?}", session.summary);
    };
    assert_eq!(tool.detail.as_deref(), Some("pnpm test --token ***"));
    assert_eq!(*since, START);
}

#[test]
fn completion_is_reported_once_with_its_duration() {
    let mut world = World::new();
    let repo = world.repo("app");
    let log = world.claude("s1", 10, &repo, &[call(0, "ls")]);
    assert_eq!(world.sessions(0)[0].status, Status::Running);

    world.append(
        &log,
        START + 3 * MINUTE,
        &[reply(3, "直しました。確認してください。")],
    );
    let (snapshot, alerts) = world.tick(1);
    let session = &snapshot.sessions[0];
    assert_eq!(kinds(&alerts), [AlertKind::Completed]);
    assert_eq!(session.last_duration, Some(3 * MINUTE));
    assert_eq!(session.turn_started_at, None);
    assert_eq!(
        session.summary,
        Summary::Text {
            text: "直しました。".into()
        }
    );
    assert!(world.tick(2).1.is_empty());
}

#[test]
fn editing_the_same_worktree_is_a_conflict() {
    let mut world = World::new();
    let (app, other) = (world.repo("app"), world.repo("other"));
    world.claude("s1", 10, &app, &[edit(0, &app.join("a.ts"))]);
    // 作業ディレクトリが別でも、変更した場所が同じなら衝突する。
    world.claude("s2", 20, &other, &[edit(0, &app.join("src/b.ts"))]);
    world.claude("s3", 30, &app, &[call(0, "ls")]);
    world.claude("s4", 40, &other, &[edit(0, &other.join("c.ts"))]);

    let conflicts = |sessions: Vec<Session>| {
        let mut found: Vec<_> = sessions
            .into_iter()
            .filter(|session| !session.conflicts.is_empty())
            .map(|session| (session.session_id, session.conflicts))
            .collect();
        found.sort();
        found
    };
    assert_eq!(
        conflicts(world.sessions(0)),
        [
            ("s1".into(), vec!["claude-code:s2".into()]),
            ("s2".into(), vec!["claude-code:s1".into()]),
        ]
    );

    world
        .store
        .set_excluded(&["claude-code:s2".into()], true)
        .unwrap();
    assert!(conflicts(world.sessions(0)).is_empty());
}

#[test]
fn harness_exit_during_a_turn_is_interrupted() {
    let mut world = World::new();
    let repo = world.repo("app");
    world.claude("s1", 10, &repo, &[call(0, "ls")]);
    world.tick(0);

    // 異常終了では `sessions/<pid>.json` が残る。
    world.processes.0.lock().unwrap().clear();
    assert_eq!(world.sessions(0)[0].status, Status::Running);
    let (snapshot, alerts) = world.tick(1);
    assert_eq!(snapshot.sessions[0].status, Status::Interrupted);
    assert_eq!(snapshot.sessions[0].process.state, ProcessState::Ended);
    assert_eq!(kinds(&alerts), [AlertKind::Interrupted]);
}

#[test]
fn a_session_ended_by_capataz_is_stopped_until_it_moves_again() {
    let mut world = World::new();
    let repo = world.repo("app");
    let log = world.claude("s1", 10, &repo, &[call(0, "ls")]);
    world.tick(0);

    assert!(world.monitor.begin_terminating("claude-code:s1"));
    assert!(!world.monitor.begin_terminating("claude-code:s1"));
    world.processes.0.lock().unwrap().clear();
    assert!(world.tick(1).1.is_empty());
    world
        .store
        .mark_terminated("claude-code:s1", START + MINUTE)
        .unwrap();
    world.monitor.end_terminating("claude-code:s1");
    let (snapshot, alerts) = world.tick(1);
    assert_eq!(snapshot.sessions[0].summary, Summary::StoppedByCapataz);
    assert!(alerts.is_empty());

    world.append(&log, START + 5 * MINUTE, &[user(5, "続けて")]);
    assert_ne!(world.sessions(5)[0].summary, Summary::StoppedByCapataz);
}

#[test]
fn only_recent_or_running_sessions_are_listed() {
    let mut world = World::new();
    let repo = world.repo("app");
    world.claude("running", 10, &repo, &[reply(1, "完了")]);
    let old = world.dir.path().join("claude/projects/-w/old.jsonl");
    world.append(&old, START, &[user(0, "古い指示"), reply(1, "完了")]);
    let empty = world.dir.path().join("claude/projects/-w/empty.jsonl");
    world.append(
        &empty,
        START,
        &[json!({"type": "custom-title", "customTitle": "x", "sessionId": "e"})],
    );

    assert_eq!(world.sessions(1).len(), 1);
    let two_days = 2 * 24 * 60;
    let ids: Vec<_> = world
        .sessions(two_days)
        .into_iter()
        .map(|s| s.session_id)
        .collect();
    assert_eq!(ids, ["running"]);
}

#[test]
fn codex_threads_use_the_index_and_hide_subagents() {
    let mut world = World::new();
    let repo = world.repo("api");
    let day = world.dir.path().join("codex/sessions/2026/12/24");
    let line = |kind: &str, payload: Value| json!({"timestamp": time(0), "type": kind, "payload": payload});
    for (id, source) in [("main", "user"), ("child", "subagent")] {
        let lines = [
            line(
                "session_meta",
                json!({"id": id, "cwd": repo, "originator": "T3 Code", "thread_source": source}),
            ),
            line("event_msg", json!({"type": "task_started"})),
        ];
        world.append(&day.join(format!("rollout-{id}.jsonl")), START, &lines);
    }
    fs::write(
        world.dir.path().join("codex/session_index.jsonl"),
        "{\"id\":\"main\",\"thread_name\":\"API の一覧\"}\n",
    )
    .unwrap();

    let sessions = world.sessions(0);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "codex:main");
    assert_eq!(sessions[0].title.as_deref(), Some("API の一覧"));
    assert_eq!(sessions[0].origin, Origin::T3Code);
    assert_eq!(sessions[0].process.state, ProcessState::Ended);

    let off = Settings {
        codex: false,
        ..Settings::default()
    };
    world.store.update_settings(off).unwrap();
    assert!(world.sessions(0).is_empty());
}

#[test]
fn writing_subagents_keep_the_parent_active() {
    let mut world = World::new();
    let repo = world.repo("app");
    let log = world.claude("s1", 10, &repo, &[call(0, "agent")]);
    let child = log.with_extension("").join("subagents/agent-a.jsonl");
    for minute in 0..=11 {
        world.append(
            &child,
            START + minute * MINUTE,
            &[json!({"isSidechain": true})],
        );
        assert_eq!(world.sessions(minute)[0].status, Status::Running);
    }
}

#[test]
fn source_files_are_never_modified() {
    fn list(dir: &Path, found: &mut Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                list(&path, found);
            } else {
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                found.push((path.clone(), fs::read(&path).unwrap(), modified));
            }
        }
        found.sort();
    }

    let mut world = World::new();
    let repo = world.repo("app");
    world.claude("s1", 10, &repo, &[call(0, "ls")]);
    let root = world.dir.path().join("claude");
    let (mut before, mut after) = (Vec::new(), Vec::new());
    list(&root, &mut before);
    for minute in 0..3 {
        world.tick(minute);
    }
    list(&root, &mut after);
    assert_eq!(before, after);
}

/// cmux のプロセスから動いているか、cmux の記録と同じプロセスなら、起動元を cmux とする。
#[test]
fn sessions_in_cmux_are_told_from_other_terminals() {
    let mut world = World::new();
    let repo = world.repo("web");
    for (id, pid) in [
        ("child", 101),
        ("tmux", 102),
        ("moved", 103),
        ("other", 104),
    ] {
        world.claude(id, pid, &repo, &[]);
    }
    let mut processes = world.processes.0.lock().unwrap();
    for process in processes.iter_mut().filter(|process| process.pid == 101) {
        process.parent = Some(50);
    }
    let shell = |pid, parent, program: &str| ProcessInfo {
        pid,
        parent: Some(parent),
        args: vec![program.into()],
        ..ProcessInfo::default()
    };
    processes.push(shell(50, 40, "-zsh"));
    processes.push(shell(40, 1, "/Applications/cmux.app/Contents/MacOS/cmux"));
    drop(processes);
    // `moved` は cmux で動かした後、ほかのターミナルで再開した。
    let seconds = START / 1000;
    let records = json!({"sessions": {
        "tmux": {"workspaceId": "w", "surfaceId": "s", "pid": 102, "pidStartSeconds": seconds},
        "moved": {"workspaceId": "w", "surfaceId": "s", "pid": 90, "pidStartSeconds": seconds},
    }});
    let home = world.dir.path().join("cmux");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("claude-hook-sessions.json"), records.to_string()).unwrap();

    let origins = |world: &mut World| -> Vec<_> {
        let mut sessions = world.sessions(0);
        sessions.sort_by_key(|session| session.process.pid);
        sessions.iter().map(|session| session.origin).collect()
    };
    let (cmux, cli) = (Origin::Cmux, Origin::ClaudeCli);
    assert_eq!(origins(&mut world), [cmux, cmux, cli, cli]);
    // 終わった後は、最後に動いていた場所のままにする。
    let running = std::mem::take(&mut *world.processes.0.lock().unwrap());
    let mut ended = world.sessions(1);
    ended.sort_by(|a, b| a.session_id.cmp(&b.session_id));
    let ended: Vec<_> = ended.iter().map(|session| session.origin).collect();
    assert_eq!(ended, [cmux, cli, cli, cmux]);
    *world.processes.0.lock().unwrap() = running;

    let off = Settings {
        cmux: false,
        ..Settings::default()
    };
    world.store.update_settings(off).unwrap();
    assert_eq!(origins(&mut world), [cli; 4]);
}

/// Herdr の端末は、常駐するサーバーの子孫として動く。
#[test]
fn sessions_in_herdr_are_told_from_the_terminal_around_it() {
    let mut world = World::new();
    let repo = world.repo("web");
    for (id, pid) in [("pane", 101), ("other", 102)] {
        world.claude(id, pid, &repo, &[]);
    }
    let shell = |pid, parent, name: &str, program: &str| ProcessInfo {
        pid,
        parent: Some(parent),
        name: name.into(),
        args: vec![program.into()],
        ..ProcessInfo::default()
    };
    {
        let mut processes = world.processes.0.lock().unwrap();
        for process in processes.iter_mut() {
            process.parent = Some(if process.pid == 101 { 50 } else { 60 });
        }
        processes.push(shell(50, 40, "zsh", "-zsh"));
        processes.push(shell(40, 30, "herdr", "herdr"));
        // Herdr を cmux の中で開いている。
        processes.push(shell(
            30,
            1,
            "cmux",
            "/Applications/cmux.app/Contents/MacOS/cmux",
        ));
        processes.push(shell(60, 1, "zsh", "-zsh"));
    }
    let mut origins: Vec<_> = world
        .sessions(0)
        .into_iter()
        .map(|session| (session.session_id, session.origin))
        .collect();
    origins.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [("other", Origin::ClaudeCli), ("pane", Origin::Herdr)];
    assert_eq!(
        origins,
        expected.map(|(id, origin)| (id.to_owned(), origin))
    );
}

/// agy の会話 `c1` の、一覧の DB と手順の DB を作る。
fn agy_databases(app: &Path, repo: &Path) -> (rusqlite::Connection, rusqlite::Connection) {
    fs::create_dir_all(app.join("conversations")).unwrap();
    let open = |name: &str| rusqlite::Connection::open(app.join(name)).unwrap();
    let list = open("conversation_summaries.db");
    list.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE conversation_summaries (conversation_id, title, workspace_uris, status,
           not_fully_idle, parent_conversation_id, nesting_depth, app_data_dir);",
    )
    .unwrap();
    list.execute(
        "INSERT INTO conversation_summaries VALUES
           ('c1', '一覧の修正', ?, 'CASCADE_RUN_STATUS_IDLE', 0, '', 0, 'antigravity-cli')",
        [json!([format!("file://{}", repo.display())]).to_string()],
    )
    .unwrap();
    let steps = open("conversations/c1.db");
    steps
        .execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE steps (idx, status); INSERT INTO steps VALUES (0, 3);")
        .unwrap();
    (list, steps)
}

/// 1つの agy の会話。一覧の DB は、会話ログより遅れて変わる。
#[test]
fn an_agy_session_is_completed_only_when_both_records_say_so() {
    let mut world = World::new();
    let repo = world.repo("app");
    let app = world.dir.path().join("gemini/antigravity-cli");
    let log = app.join("brain/c1/.system_generated/logs/transcript.jsonl");
    let step = |minute: u32, kind: &str, rest: Value| {
        let mut line = json!({"type": kind, "status": "DONE", "created_at": time(minute)});
        line.as_object_mut()
            .unwrap()
            .extend(rest.as_object().unwrap().clone());
        line
    };
    let run =
        json!({"tool_calls": [{"name": "run_command", "args": {"CommandLine": "\"pnpm test\""}}]});
    let (list, steps) = agy_databases(&app, &repo);
    // 更新時刻だけで変化を見分けるので、同じ時刻にならないようにする。
    let set = |status: &str, not_fully_idle: bool| {
        std::thread::sleep(Duration::from_millis(5));
        let query = "UPDATE conversation_summaries SET status = ?, not_fully_idle = ?";
        list.execute(
            query,
            (format!("CASCADE_RUN_STATUS_{status}"), not_fully_idle),
        )
        .unwrap();
    };
    world.processes.0.lock().unwrap().push(ProcessInfo {
        pid: 10,
        parent: Some(1),
        started_at: START,
        name: "agy".into(),
        args: vec!["agy".into()],
        conversations: vec!["c1".into()],
        ..ProcessInfo::default()
    });
    let check = |world: &mut World, minute, expected| {
        let (snapshot, alerts) = world.tick(minute);
        assert_eq!(snapshot.sessions.len(), 1);
        let session = snapshot.sessions[0].clone();
        assert_eq!(session.status, expected, "{minute}分");
        let completed = alerts
            .iter()
            .any(|alert| alert.kind == AlertKind::Completed);
        (session, completed)
    };

    // 指示した直後。DB はまだ変わっていない。
    let request = json!({"content": "<USER_REQUEST>\n直して\n</USER_REQUEST>"});
    world.append(&log, START, &[step(0, "USER_INPUT", request)]);
    let (session, _) = check(&mut world, 0, Status::Running);
    assert_eq!(session.id, "agy:c1");
    assert_eq!(
        (session.origin, session.process.pid),
        (Origin::AgyCli, Some(10))
    );
    assert_eq!(session.title.as_deref(), Some("一覧の修正"));
    assert_eq!(session.project, "app");

    // 承認待ちは、手順の DB だけに記録される。
    set("RUNNING", true);
    world.append(&log, START + MINUTE, &[step(1, "PLANNER_RESPONSE", run)]);
    check(&mut world, 1, Status::Running);
    steps
        .execute_batch("INSERT INTO steps VALUES (1, 9)")
        .unwrap();
    let (session, _) = check(&mut world, 1, Status::Waiting);
    assert!(matches!(session.summary, Summary::Tool { .. }));
    steps.execute_batch("UPDATE steps SET status = 3").unwrap();

    // 途中の発言は、最後の返事と同じ形で残る。
    let text = |text: &str| json!({"content": text});
    let lines = [
        step(2, "GENERIC", json!({})),
        step(2, "PLANNER_RESPONSE", text("結果を待ちます。")),
    ];
    world.append(&log, START + 2 * MINUTE, &lines);
    assert!(!check(&mut world, 2, Status::Running).1);

    // 裏の処理の結果を待つ間も、終わっていない。
    set("IDLE", true);
    let (session, completed) = check(&mut world, 3, Status::Running);
    assert_eq!(session.summary, Summary::BackgroundTasks { count: 1 });
    assert!(!completed);

    set("IDLE", false);
    world.append(
        &log,
        START + 4 * MINUTE,
        &[step(4, "PLANNER_RESPONSE", text("直しました。"))],
    );
    let (session, completed) = check(&mut world, 4, Status::Completed);
    assert!(completed);
    assert_eq!(session.last_duration, Some(4 * MINUTE));
    assert!(!check(&mut world, 5, Status::Completed).1);

    // 返事が始まる前に止めると、DB だけが元に戻る。
    let again = |minute| step(minute, "USER_INPUT", json!({"content": "もう一度"}));
    world.append(&log, START + 6 * MINUTE, &[again(6)]);
    check(&mut world, 6, Status::Running);
    let (session, _) = check(&mut world, 7, Status::Stopped);
    assert_eq!(session.summary, Summary::StoppedByUser);

    // 処理の途中で終わると、DB には処理中のまま残る。
    world.append(&log, START + 8 * MINUTE, &[again(8)]);
    set("RUNNING", true);
    check(&mut world, 8, Status::Running);
    world.processes.0.lock().unwrap().clear();
    check(&mut world, 9, Status::Running);
    check(&mut world, 10, Status::Interrupted);

    let mut settings = world.store.settings().clone();
    settings.agy = false;
    world.store.update_settings(settings).unwrap();
    assert!(world.sessions(11).is_empty());
}
