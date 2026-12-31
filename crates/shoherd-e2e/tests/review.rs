//! レビューで見つかった不具合の再発を防ぐ。

use std::fs;
use std::process::Command;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::json;
use shoherd_adapters::ProcessInfo;
use shoherd_core::{
    DiskKind, DiskView, FolderKind, InUse, Load, Origin, ProcessState, Status, TerminateBlock,
};
use shoherd_e2e::world::{MINUTE, World, ago, agy, claude, codex, grok, now};
use shoherd_service::{
    DesignError, Destination, Error, IconPreviews, Maker, Service, Settings, TerminateResult,
    TrayIcon,
};

const A: &str = "00000000-0000-0000-0000-00000000000a";
const B: &str = "00000000-0000-0000-0000-00000000000b";

struct Scene {
    world: World,
    service: Service,
    repo: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let service = world.service("ja", Duration::from_millis(300), false);
    Scene {
        repo: world.repo("app"),
        service,
        world,
        _dir: dir,
    }
}

impl Scene {
    fn start_codex(&self, pid: u32, ago: i64, args: &[&str]) {
        self.world.fake.start(pid, 1, now() - ago, args);
        let mut state = self.world.fake.state();
        state.processes.get_mut(&pid).unwrap().cwd = Some(self.repo.clone());
    }

    fn finished_codex(&self, id: &str, created: i64, ended: i64, launcher: &str) {
        let mut lines = codex::start(created, id, &self.repo, launcher, "直して");
        lines.push(codex::complete(ended, "直しました。"));
        self.world.append(&self.world.codex_log(id), &lines, ended);
    }

    fn pid(&self, id: &str) -> Option<u32> {
        let snapshot = self.service.snapshot();
        let found = snapshot
            .sessions
            .iter()
            .find(|session| session.session_id == id);
        found.unwrap().process.pid
    }

    fn status(&self) -> Status {
        self.service.snapshot().sessions[0].status
    }

    fn notified(&self) -> usize {
        self.world.fake.state().notified.len()
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
    }
}

#[test]
fn an_old_codex_conversation_is_not_a_way_to_stop_the_new_one() {
    let scene = scene();
    scene.start_codex(30, 10 * MINUTE, &["codex"]);
    scene.finished_codex(A, 10 * MINUTE - 2000, 8 * MINUTE, "codex-tui");
    scene.service.step();
    assert_eq!(scene.pid(A), Some(30));

    // `/new` で次の会話に移る。監視より前に作られた時刻なので、持ち主は決められない。
    let lines = codex::start(MINUTE, B, &scene.repo, "codex-tui", "次");
    scene.world.append(&scene.world.codex_log(B), &lines, 0);
    scene.service.step();
    assert_eq!((scene.pid(A), scene.pid(B)), (None, None));
    assert_eq!(
        scene.service.terminate(&format!("codex:{A}"), false),
        Err(Error::Blocked(TerminateBlock::Unknown))
    );
    assert!(scene.world.fake.state().signals.is_empty());
}

#[test]
fn a_finished_codex_exec_does_not_point_at_an_idle_screen_or_server() {
    for args in [&["codex"][..], &["codex", "mcp-server"]] {
        let scene = scene();
        scene.start_codex(30, 10 * MINUTE, args);
        scene.finished_codex(A, 10 * MINUTE - 2000, 8 * MINUTE, "codex_exec");
        scene.service.step();
        assert_eq!(scene.pid(A), None);
        assert!(
            scene
                .service
                .terminate(&format!("codex:{A}"), false)
                .is_err()
        );
        assert!(scene.world.fake.state().signals.is_empty());
    }
}

#[test]
fn a_codex_conversation_resumed_elsewhere_is_not_interrupted() {
    let scene = scene();
    scene.start_codex(30, 10 * MINUTE, &["codex"]);
    scene.finished_codex(A, 10 * MINUTE - 2000, 8 * MINUTE, "codex-tui");
    scene.service.step();
    scene.world.fake.state().exit(30);
    scene.service.step();
    std::thread::sleep(Duration::from_millis(5200));

    for pid in [31, 32] {
        scene.start_codex(pid, 1000, &["codex"]);
    }
    let lines = codex::start(0, A, &scene.repo, "codex-tui", "続き");
    scene
        .world
        .append(&scene.world.codex_log(A), &lines[1..], 0);
    scene.service.step();
    assert_eq!(scene.status(), Status::Running);
    assert_eq!(scene.notified(), 0);
}

#[test]
fn a_codex_turn_longer_than_the_part_that_is_read_is_listed() {
    let scene = scene();
    let mut lines = codex::start(9 * MINUTE, A, &scene.repo, "codex-tui", "直して");
    let output = "x".repeat(1 << 20);
    for number in 0..18 {
        for payload in [
            json!({"type": "function_call", "name": "exec_command", "call_id": number.to_string(), "arguments": "{\"cmd\":\"ls\"}"}),
            json!({"type": "function_call_output", "call_id": number.to_string(), "output": output}),
        ] {
            let at = shoherd_e2e::world::ago(MINUTE);
            lines.push(json!({"type": "response_item", "timestamp": at, "payload": payload}));
        }
    }
    scene.world.append(&scene.world.codex_log(A), &lines, 0);
    scene.start_codex(30, 10 * MINUTE, &["codex"]);
    scene.service.step();
    assert_eq!(scene.status(), Status::Running);
}

/// 前回の監視の後に終わった処理は、設定の変更が先に気付いても知らせる。
#[test]
fn a_completion_noticed_by_another_operation_is_still_reported() {
    let scene = scene();
    let log = scene.world.claude_log(&scene.repo, "s1");
    let start = claude::prompt(MINUTE, &scene.repo, "s1", "直して");
    scene.world.append(&log, &[start], 0);
    scene.world.run_claude(10, "s1", now() - 2 * MINUTE);
    scene.service.step();
    scene
        .world
        .append(&log, &[claude::reply(0, "直しました。")], 0);
    scene.service.set_excluded(&["other".into()], true).unwrap();
    assert_eq!(scene.notified(), 1);
    scene.service.step();
    assert_eq!(scene.notified(), 1);

    // 一時停止中に終わったものは、再開しても知らせない。
    let start = claude::prompt(0, &scene.repo, "s1", "次");
    scene.world.append(&log, &[start], 0);
    scene.service.step();
    let on = scene.service.settings();
    let off = Settings {
        monitoring: false,
        ..on.clone()
    };
    scene.service.update_settings(off).unwrap();
    let done = claude::reply(-1000, "終わりました。");
    scene.world.append(&log, &[done], 0);
    scene.service.update_settings(on).unwrap();
    scene.service.step();
    assert_eq!(scene.status(), Status::Completed);
    assert_eq!(scene.notified(), 1);
}

/// 止めている間は勝手に変わらず、利用者の操作だけを反映する。
#[test]
fn a_paused_list_changes_only_when_the_user_acts() {
    let scene = scene();
    let log = scene.world.claude_log(&scene.repo, "s1");
    let start = claude::prompt(MINUTE, &scene.repo, "s1", "直して");
    scene.world.append(&log, &[start], 0);
    scene.world.run_claude(10, "s1", now() - 2 * MINUTE);
    let off = Settings {
        monitoring: false,
        ..scene.service.settings()
    };
    scene.service.update_settings(off).unwrap();
    assert_eq!(scene.status(), Status::Running);

    let done = claude::reply(0, "終わりました。");
    scene.world.append(&log, &[done], 0);
    scene.service.step();
    assert_eq!(scene.status(), Status::Running);

    // 起動し直しても、一覧は一度だけ作る。
    let restarted = scene.world.service("ja", Duration::ZERO, false);
    restarted.step();
    assert!(restarted.snapshot().ready);
    let taken_at = restarted.snapshot().taken_at;
    std::thread::sleep(Duration::from_millis(5));
    restarted.step();
    assert_eq!(restarted.snapshot().taken_at, taken_at);

    let id = "claude-code:s1";
    scene.service.set_excluded(&[id.into()], true).unwrap();
    assert!(scene.service.snapshot().sessions[0].excluded);
    scene.service.set_excluded(&[id.into()], false).unwrap();
    scene.service.terminate(id, false).unwrap();
    assert_eq!(scene.status(), Status::Stopped);
    let process = &scene.service.snapshot().sessions[0].process;
    assert_eq!(process.blocked, Some(TerminateBlock::Ended));
    assert_eq!(scene.notified(), 0);
}

#[test]
fn the_tray_lists_recent_sessions_that_are_watched() {
    let scene = scene();
    for (number, ago) in [(1, 7), (2, 6), (3, 5), (4, 4), (5, 3), (6, 2), (7, 1)] {
        let id = format!("s{number}");
        let log = scene.world.claude_log(&scene.repo, &id);
        let prompt = claude::prompt(ago * MINUTE, &scene.repo, &id, &"長".repeat(40));
        let reply = claude::reply(ago * MINUTE - 1000, "直しました。");
        scene.world.append(&log, &[prompt, reply], ago * MINUTE);
    }
    let hidden = "claude-code:s6".to_owned();
    scene.service.set_excluded(&[hidden], true).unwrap();
    let sessions = scene.service.tray().sessions;
    let ids: Vec<_> = sessions.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(
        ids,
        ["s7", "s5", "s4", "s3", "s2"].map(|id| format!("claude-code:{id}"))
    );
    assert_eq!(sessions[0].title, format!("{}…", "長".repeat(30)));
    assert_eq!(sessions[0].status, Status::Completed);
    assert_eq!(sessions[0].label, "完了");
}

/// メニューの文は、設定で言語を変えると、すぐに変わる。
#[test]
fn the_app_menu_follows_the_language_setting() {
    let scene = scene();
    let shown = || scene.world.fake.state().language.clone();
    scene.service.show_language();
    assert_eq!(shown(), "ja");
    assert_eq!(scene.service.tray().quit, "ShoHerdを終了");
    let french = Settings {
        language: "fr".into(),
        ..scene.service.settings()
    };
    scene.service.update_settings(french).unwrap();
    assert_eq!(shown(), "fr");
    assert_eq!(scene.service.tray().quit, "Quitter ShoHerd");
}

#[test]
fn a_log_location_can_start_with_the_home_mark() {
    let scene = scene();
    let settings = Settings {
        claude_home: Some("~/logs/claude".into()),
        codex_home: Some("logs".into()),
        ..scene.service.settings()
    };
    let saved = scene.service.update_settings(settings).unwrap();
    let home = scene.world.root.join("work");
    assert_eq!(saved.claude_home, Some(home.join("logs/claude")));
    assert_eq!(saved.codex_home, None);
}

#[test]
fn a_failed_stop_does_not_repeat_the_completion() {
    let scene = scene();
    let log = scene.world.claude_log(&scene.repo, "s1");
    let start = claude::prompt(MINUTE, &scene.repo, "s1", "直して");
    scene.world.append(&log, &[start], 0);
    scene.world.run_claude(10, "s1", now() - 2 * MINUTE);
    scene.world.fake.state().protected.insert(10);
    scene.service.step();
    scene
        .world
        .append(&log, &[claude::reply(0, "直しました。")], 0);
    scene.service.step();
    let result = std::thread::scope(|scope| {
        let stopping = scope.spawn(|| scene.service.terminate("claude-code:s1", false));
        std::thread::sleep(Duration::from_millis(100));
        scene.service.step();
        stopping.join().unwrap()
    });
    let Ok(TerminateResult::Remaining { denied, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(denied, 1);
    scene.service.step();
    assert_eq!(scene.notified(), 1);
}

#[test]
fn servers_in_the_group_of_the_harness_are_not_left_behind() {
    let scene = scene();
    let start = now() - 2 * MINUTE;
    let lines = [
        claude::prompt(2 * MINUTE, &scene.repo, "s1", "直して"),
        claude::interrupted(MINUTE),
    ];
    let log = scene.world.claude_log(&scene.repo, "s1");
    scene.world.append(&log, &lines, 0);
    scene.world.run_claude(10, "s1", start - 1000);
    let fake = &scene.world.fake;
    fake.start(11, 10, start + 1000, &["node", "mcp"]);
    for pid in [10, 11] {
        fake.state().processes.get_mut(&pid).unwrap().group = Some(5);
    }
    scene.service.step();
    assert_eq!(scene.status(), Status::Stopped);
}

#[test]
fn an_agent_lost_with_its_process_does_not_hold_the_completion() {
    let scene = scene();
    let launched = json!({"type": "user", "timestamp": shoherd_e2e::world::ago(60 * MINUTE),
        "toolUseResult": {"status": "async_launched", "agentId": "a1"},
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t"}]}});
    let lines = [
        claude::prompt(61 * MINUTE, &scene.repo, "s1", "直して"),
        launched,
        claude::prompt(3 * MINUTE, &scene.repo, "s1", "続けて"),
        claude::reply(MINUTE, "直しました。"),
    ];
    let log = scene.world.claude_log(&scene.repo, "s1");
    scene.world.append(&log, &lines, 0);
    scene.world.run_claude(10, "s1", now() - 5 * MINUTE);
    scene.service.step();
    assert_eq!(scene.status(), Status::Completed);
}

/// 濁点の表し方や大文字と小文字が Git の記録と違っても、管理しているフォルダは一覧に出さない。
#[test]
fn tracked_folders_are_not_listed_whatever_their_names_look_like() {
    let scene = scene();
    fs::remove_dir_all(scene.repo.join(".git")).unwrap();
    scene.git(&["init"]);
    for name in ["テ\u{3099}ザイン", "Assets"] {
        scene.world.folder(&scene.repo.join(name), 1);
    }
    let lines = claude::command(MINUTE, 0, &scene.repo);
    let log = scene.world.claude_log(&scene.repo, "s1");
    scene.world.append(&log, &lines, 0);
    let kinds = || {
        let entries = scene.service.measure(DiskView::Storage).entries;
        let made = entries
            .into_iter()
            .filter(|entry| entry.kind == DiskKind::CreatedFolder);
        made.map(|entry| entry.folder).collect::<Vec<_>>()
    };
    assert_eq!(kinds(), [Some(FolderKind::Unknown); 2]);
    scene.git(&["add", "."]);
    assert_eq!(kinds(), []);
    // Linux では、大文字と小文字の違う名前は別のフォルダになる。
    if cfg!(target_os = "macos") {
        fs::rename(scene.repo.join("Assets"), scene.repo.join("assets")).unwrap();
        assert_eq!(kinds(), []);
    }
}

#[test]
fn a_conversation_opened_again_but_not_written_is_in_use() {
    for (args, expected) in [
        (vec!["codex", "resume", A], InUse::Running),
        (vec!["codex", "resume"], InUse::Unknown),
    ] {
        let scene = scene();
        scene.finished_codex(A, 61 * MINUTE, 60 * MINUTE, "codex-tui");
        scene.start_codex(30, 5 * MINUTE, &args);
        scene.service.step();
        let entries = scene.service.measure(DiskView::History).entries;
        let plan = scene
            .service
            .plan_cleanup(DiskView::History, &entries[0].id, None)
            .unwrap();
        assert_eq!((plan.count, plan.in_use), (0, vec![(expected, 1)]));
        assert_ne!(
            scene.service.snapshot().sessions[0].process.state,
            ProcessState::Alive
        );
    }
}

#[test]
fn the_tray_animation_follows_the_memory_of_watched_sessions() {
    let scene = scene();
    scene.begin("s1", "cli");
    scene.begin("s2", "cli");
    let load = |scene: &Scene| scene.world.fake.state().tray.as_ref().unwrap().load;
    // 行の警告色では動かないようにして、合計だけを確かめる。
    let settings = Settings {
        memory_warning_mb: 1 << 20,
        ..scene.service.settings()
    };
    scene.service.update_settings(settings).unwrap();
    // PC のメモリは 32 GiB。監視していないプロセスは、いくら使っても数えない。
    scene.world.fake.start(900, 1, now(), &["other"]);
    let set = |pid, gib: u64| {
        let mut state = scene.world.fake.state();
        state.processes.get_mut(&pid).unwrap().memory = gib << 30;
    };
    let (first, second) = (100 + u32::from(b'1'), 100 + u32::from(b'2'));
    set(900, 30);
    for (gib, expected) in [
        ((1, 1), Load::Working),
        ((5, 4), Load::Working),
        ((5, 5), Load::Light),
        ((20, 11), Load::Extreme),
        ((10, 10), Load::Moderate),
    ] {
        set(first, gib.0);
        set(second, gib.1);
        scene.service.step();
        assert_eq!(load(&scene), expected, "{gib:?} GiB");
    }

    // 監視対象から外すと、その分は数えない。
    let id = ["claude-code:s1".to_owned()];
    scene.service.set_excluded(&id, true).unwrap();
    assert_eq!(load(&scene), Load::Light);
    scene.service.set_excluded(&id, false).unwrap();

    // 切り替えは、次の監視を待たずに反映する。
    let change = |tray_animation| {
        let settings = Settings {
            tray_animation,
            ..scene.service.settings()
        };
        scene.service.update_settings(settings).unwrap();
    };
    change(false);
    assert_eq!(load(&scene), Load::Calm);
    change(true);
    assert_eq!(load(&scene), Load::Moderate);
}

/// メモリの合計が PC の 30% に届かなくても、行が警告色になれば速くなる。
#[test]
fn the_tray_animation_speeds_up_when_a_row_turns_to_the_warning_color() {
    let scene = scene();
    scene.begin("s1", "cli");
    scene.begin("s2", "cli");
    let load = |scene: &Scene| scene.world.fake.state().tray.as_ref().unwrap().load;
    let set = |id: u8, cpu: f32, mb: u64| {
        let mut state = scene.world.fake.state();
        let process = state.processes.get_mut(&(100 + u32::from(id))).unwrap();
        (process.cpu, process.memory) = (cpu, mb << 20);
    };
    // 警告色になるのは、CPU が 80%、メモリが 2048 MB から。
    for ((cpu, mb), expected) in [
        ((79.0, 2047), Load::Working),
        ((80.0, 100), Load::Light),
        ((4.0, 2048), Load::Light),
        ((161.0, 4300), Load::Moderate),
        ((700.0, 100), Load::Extreme),
    ] {
        // 警告色でない行が並んでいても、合わせて数えない。
        set(b'1', 50.0, 1500);
        set(b'2', cpu, mb);
        scene.service.step();
        assert_eq!(load(&scene), expected, "{cpu}% {mb} MB");
    }

    // GPU で学習すると CPU はほとんど使わないので、GPU だけでも速くする。
    for (gpu, expected) in [
        (49.0, Load::Working),
        (50.0, Load::Light),
        (95.0, Load::Extreme),
    ] {
        set(b'2', 1.0, 100);
        let mut state = scene.world.fake.state();
        state
            .processes
            .get_mut(&(100 + u32::from(b'2')))
            .unwrap()
            .gpu = gpu;
        drop(state);
        scene.service.step();
        assert_eq!(load(&scene), expected, "GPU {gpu}%");
    }
    let mut state = scene.world.fake.state();
    state
        .processes
        .get_mut(&(100 + u32::from(b'2')))
        .unwrap()
        .gpu = 0.0;
    drop(state);
    set(b'2', 700.0, 100);

    // 基準を変えると、次の監視を待たずに反映する。
    let settings = Settings {
        cpu_warning: 1000,
        ..scene.service.settings()
    };
    scene.service.update_settings(settings).unwrap();
    assert_eq!(load(&scene), Load::Working);
}

/// 負荷が低くても、監視中のセッションが1つでも進行中なら動く。
#[test]
fn the_tray_icon_moves_while_any_watched_session_is_in_progress() {
    let scene = scene();
    let load = || scene.world.fake.state().tray.as_ref().unwrap().load;
    scene.service.step();
    assert_eq!(load(), Load::Calm);
    scene.begin("s1", "cli");
    scene.begin("s2", "cli");
    assert_eq!(load(), Load::Working);
    scene.end("s1");
    assert_eq!(load(), Load::Working);

    let id = ["claude-code:s2".to_owned()];
    scene.service.set_excluded(&id, true).unwrap();
    assert_eq!(load(), Load::Calm);
    scene.service.set_excluded(&id, false).unwrap();
    assert_eq!(load(), Load::Working);
    scene.end("s2");
    assert_eq!(load(), Load::Calm);
}

/// 共有のサーバーの値はアプリ全体のものなので、行の基準とは比べない。合計には入れる。
#[test]
fn a_shared_server_moves_the_tray_icon_only_through_the_total() {
    let scene = scene();
    let app = "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT";
    scene.start_codex(50, 10 * MINUTE, &[app]);
    scene
        .world
        .fake
        .start(51, 50, now() - 10 * MINUTE, &["codex", "app-server"]);
    scene.finished_codex(A, 5 * MINUTE, MINUTE, "Codex Desktop");
    // PC のメモリは 32 GiB。
    for (gib, expected) in [(9, Load::Calm), (10, Load::Light)] {
        {
            let mut state = scene.world.fake.state();
            let server = state.processes.get_mut(&51).unwrap();
            (server.cpu, server.memory) = (700.0, gib << 30);
        }
        scene.service.step();
        let state = scene.service.snapshot().sessions[0].process.state;
        assert_eq!(state, ProcessState::Shared);
        let load = scene.world.fake.state().tray.as_ref().unwrap().load;
        assert_eq!(load, expected, "{gib} GiB");
    }
}

#[test]
fn an_icon_is_shown_only_after_it_is_adopted() {
    let scene = scene();
    let design = |name: &str, x: f64| {
        let points = json!([{"x": 4, "y": 4}, {"x": x, "y": 6}, {"x": 9, "y": 20}]);
        json!({"name": name, "parts": [
            {"shape": "polygon", "ink": "fill", "width": 2, "points": points, "motions": []},
        ]})
    };
    let create = |answer, refine| {
        scene.world.fake.state().answer = answer;
        let service = &scene.service;
        service.create_icon(&Maker::default(), "走る猫", refine)
    };
    let shown = |scene: &Scene| scene.service.tray().icon.map(|icon| icon.title());
    let asked = || scene.world.fake.state().asked.last().unwrap().clone();
    let choose = |tray_icon| {
        let settings = Settings {
            tray_icon,
            custom_icon: Some("猫".into()),
            ..scene.service.settings()
        };
        scene.service.update_settings(settings).unwrap();
    };

    assert_eq!(shown(&scene).as_deref(), Some("羊"));
    // 作っただけでは変わらない。作れなかったときは、前の案が残る。
    assert_eq!(create(Some(design("猫", 20.0)), false).unwrap().name, "猫");
    assert!(!asked().contains("The current icon is below"));
    choose(TrayIcon::Custom);
    assert_eq!(shown(&scene).as_deref(), Some("羊"));
    let empty = json!({"name": "空", "parts": []});
    let failed = |error| Err(Error::Icon(error));
    assert_eq!(create(Some(empty), false), failed(DesignError::Unusable));
    assert_eq!(
        create(Some(json!("猫")), false),
        failed(DesignError::Unusable)
    );
    assert_eq!(create(None, false), failed(DesignError::Refused));
    assert_eq!(scene.service.icon_previews().custom, None);

    scene.service.adopt_icon().unwrap();
    choose(TrayIcon::Custom);
    assert_eq!(shown(&scene).as_deref(), Some("猫"));
    let IconPreviews {
        sheep,
        dog,
        penguin,
        rocket,
        custom,
    } = scene.service.icon_previews();
    for preview in [sheep, dog, penguin, rocket, custom] {
        let moving = preview.unwrap().moving;
        assert!(moving.starts_with("data:image/png;base64,"));
    }

    // 直すときは、今の案を添えて頼む。使うと決めるまでは、前のアイコンのまま。
    create(Some(design("子猫", 21.0)), false).unwrap();
    create(Some(design("太い猫", 22.0)), true).unwrap();
    assert!(asked().contains("子猫"));
    assert_eq!(shown(&scene).as_deref(), Some("猫"));
    choose(TrayIcon::Sheep);
    assert_eq!(shown(&scene).as_deref(), Some("羊"));
    for (preset, name) in [
        (TrayIcon::Dog, "犬"),
        (TrayIcon::Penguin, "ペンギン"),
        (TrayIcon::Rocket, "ロケット"),
    ] {
        choose(preset);
        assert_eq!(shown(&scene).as_deref(), Some(name));
    }
    choose(TrayIcon::Wave);
    assert_eq!(shown(&scene), None);
}

/// 新しく終わったセッションの数と、メニューに印が付いたセッション。
fn unnoticed(service: &Service) -> (usize, Vec<String>) {
    let tray = service.tray();
    let new = tray.sessions.into_iter().filter(|session| session.is_new);
    (tray.unnoticed, new.map(|session| session.id).collect())
}

impl Scene {
    /// 進行中のセッションを1つ始める。
    fn begin(&self, id: &str, entrypoint: &str) {
        let mut start = claude::prompt(MINUTE, &self.repo, id, "直して");
        start["entrypoint"] = entrypoint.into();
        let log = self.world.claude_log(&self.repo, id);
        self.world.append(&log, &[start], 0);
        let pid = 100 + u32::from(id.as_bytes()[1]);
        self.world.run_claude(pid, id, now() - 2 * MINUTE);
        self.service.step();
    }

    fn end(&self, id: &str) {
        let log = self.world.claude_log(&self.repo, id);
        self.world
            .append(&log, &[claude::reply(0, "直しました。")], 0);
        self.service.step();
    }

    fn bring_to_front(&self, app: &str) {
        self.world.fake.state().frontmost = Some(app.into());
        self.service.refresh_tray();
    }
}

/// specs/Attention.tla の UnseenIsMarked と SeenIsCleared。
#[test]
fn a_completion_is_marked_until_the_user_notices_it() {
    let scene = scene();
    scene.begin("s1", "cli");
    scene.begin("s2", "claude-vscode");
    assert_eq!(unnoticed(&scene.service), (0, vec![]));
    scene.end("s1");
    scene.end("s2");
    assert_eq!(unnoticed(&scene.service).0, 2);

    // ほかのアプリを使っていても消えず、元のアプリを手前に出すと、その分だけ消える。
    scene.bring_to_front("com.google.Chrome");
    assert_eq!(unnoticed(&scene.service).0, 2);
    scene.bring_to_front("com.microsoft.VSCode");
    let left = (1, vec!["claude-code:s1".to_owned()]);
    assert_eq!(unnoticed(&scene.service), left);

    // 次の指示を送れば、前の結果は見ている。
    let log = scene.world.claude_log(&scene.repo, "s1");
    let next = claude::prompt(0, &scene.repo, "s1", "次");
    scene.world.append(&log, &[next], 0);
    scene.service.step();
    assert_eq!(unnoticed(&scene.service), (0, vec![]));
}

/// 一覧で緑の点が付くセッション。
fn unread(service: &Service) -> Vec<String> {
    let snapshot = service.snapshot();
    let unread = snapshot.sessions.iter().filter(|session| session.unread);
    let mut ids: Vec<_> = unread.map(|session| session.session_id.clone()).collect();
    ids.sort();
    ids
}

/// specs/Unread.tla の UnseenStaysMarked と SeenIsCleared。
#[test]
fn the_dot_of_a_completion_goes_away_when_its_app_is_opened() {
    let scene = scene();
    scene.bring_to_front("com.microsoft.VSCode");
    for (id, entrypoint) in [("s1", "cli"), ("s2", "claude-vscode")] {
        scene.begin(id, entrypoint);
    }
    // 終わる前に元のアプリを見ていても、結果を見たことにはならない。
    scene.bring_to_front("com.google.Chrome");
    std::thread::sleep(Duration::from_millis(20));
    scene.end("s1");
    scene.end("s2");
    assert_eq!(unread(&scene.service), ["s1", "s2"]);
    // ShoHerd の一覧に並んでいるのを見ただけでは消えない。
    scene.bring_to_front("app.product.shoherd");
    assert_eq!(unread(&scene.service), ["s1", "s2"]);

    scene.bring_to_front("com.microsoft.VSCode");
    scene.bring_to_front("com.google.Chrome");
    assert_eq!(unread(&scene.service), ["s1"]);

    // 起動し直しても戻らない。元のアプリが分からないものは、行を押すと消える。
    let service = (scene.world).service("ja", Duration::from_millis(300), false);
    service.step();
    assert_eq!(unread(&service), ["s1"]);
    assert!(service.open_session("claude-code:s1").is_err());
    assert!(unread(&service).is_empty());
    service.step();
    assert!(unread(&service).is_empty());
}

/// specs/Alerts.tla の AppearsQuietly と、specs/Unread.tla の SeenStaysSeen。
#[test]
fn sessions_that_come_back_into_view_are_neither_reported_nor_unread() {
    let mut scene = scene();
    let config = scene.world.root.join("config/settings.json");
    scene.world.write(&config, r#"{"unread_since": 1}"#, 0);
    scene.service = scene.world.service("ja", Duration::from_millis(300), false);
    let hour = 60 * MINUTE;
    scene.finished_codex(A, 31 * hour, 30 * hour, "Codex Desktop");
    scene.finished_codex(B, 2 * hour, hour, "Codex Desktop");
    let change = |change: &dyn Fn(&mut Settings)| {
        let mut settings = scene.service.settings();
        change(&mut settings);
        scene.service.update_settings(settings).unwrap();
        scene.service.step();
        scene.service.snapshot().sessions.len()
    };
    scene.service.step();
    assert_eq!(unread(&scene.service), [B]);

    // 期間を延ばして出てきたものは、前に見ていたかが分からない。
    assert_eq!(change(&|settings| settings.listed_hours = 48), 2);
    assert_eq!(unread(&scene.service), [B]);

    // 確認したものは、一覧から外して戻しても、確認済みのまま。
    scene.service.open_session(&format!("codex:{B}")).unwrap();
    assert_eq!(change(&|settings| settings.chat_gpt = false), 0);
    assert_eq!(change(&|settings| settings.chat_gpt = true), 2);
    assert!(unread(&scene.service).is_empty());
    assert_eq!(scene.notified(), 0);
}

/// 一覧には出さないが、使っている間は会話履歴からも移せない。
#[test]
fn a_session_of_the_claude_app_is_not_watched_but_stays_protected() {
    let scene = scene();
    scene.begin("s1", "cli");
    scene.begin("s2", "claude-desktop");
    let listed = |scene: &Scene| -> Vec<_> {
        let snapshot = scene.service.snapshot();
        snapshot.sessions.iter().map(|one| one.id.clone()).collect()
    };
    assert_eq!(listed(&scene), ["claude-code:s1"]);
    scene.end("s2");
    assert_eq!(listed(&scene), ["claude-code:s1"]);
    assert_eq!(unnoticed(&scene.service), (0, vec![]));

    let history = scene.service.measure(DiskView::History);
    let entry = &history.entries[0];
    assert_eq!(entry.count, 2);
    let plan = scene
        .service
        .plan_cleanup(DiskView::History, &entry.id, None);
    assert_eq!(plan.unwrap().count, 0);
}

/// specs/Attention.tla の NoticeNotLost。
#[test]
fn a_completion_while_the_menu_is_open_keeps_its_mark() {
    let scene = scene();
    for id in ["s1", "s2"] {
        scene.begin(id, "cli");
    }
    scene.end("s1");
    scene.service.open_attention();
    scene.end("s2");
    scene.service.close_attention();
    let left = (1, vec!["claude-code:s2".to_owned()]);
    assert_eq!(unnoticed(&scene.service), left);
    scene.service.open_attention();
    scene.service.close_attention();
    assert_eq!(unnoticed(&scene.service), (0, vec![]));
}

/// T3 Code では、手前にあるだけでは消さず、そのスレッドを見たときに消す。
#[test]
fn a_thread_of_t3_code_is_noticed_when_it_is_visited() {
    let scene = scene();
    let db = t3_database(&scene);
    for id in ["s1", "s2"] {
        scene.begin(id, "cli");
    }
    // 監視を始めた時刻と同じミリ秒に終わると、未確認にならない。
    std::thread::sleep(Duration::from_millis(20));
    for id in ["s1", "s2"] {
        scene.end(id);
    }
    assert_eq!(unnoticed(&scene.service).0, 2);

    let visit = "UPDATE orchestration_v2_projection_threads
         SET payload_json = json_object('lastVisitedAt', ?1) WHERE thread_id = 'a'";
    let at = shoherd_e2e::world::ago(-1000);
    // 更新時刻の違いで変化に気づくため、時刻が進むのを待つ。
    std::thread::sleep(Duration::from_millis(20));
    db.execute(visit, [at]).unwrap();
    // 開いたままのスレッドには、見ていなくても時刻が付く。手前にないうちは消さない。
    scene.bring_to_front("com.google.Chrome");
    assert_eq!(unnoticed(&scene.service).0, 2);
    assert_eq!(unread(&scene.service), ["s1", "s2"]);
    // 手前に来た直後は、もう一方も見ているかもしれないので、印を見せずに待つ。
    scene.bring_to_front("com.t3tools.t3code");
    assert_eq!(unnoticed(&scene.service), (0, vec![]));
    assert_eq!(unread(&scene.service), ["s2"]);
    scene.bring_to_front("com.google.Chrome");
    let left = (1, vec!["claude-code:s2".to_owned()]);
    assert_eq!(unnoticed(&scene.service), left);
}

/// specs/Alerts.tla の SilentStaysSilent。会話を分岐しただけでは、終わったことにしない。
#[test]
fn copying_a_conversation_is_not_a_completion() {
    let scene = scene();
    scene.service.step();
    let copy = |mut line: serde_json::Value| {
        line["forkedFrom"] = json!({"sessionId": "s0"});
        line
    };
    let lines = [
        copy(claude::prompt(MINUTE, &scene.repo, "s1", "直して")),
        copy(claude::reply(0, "途中です。")),
    ];
    let log = scene.world.claude_log(&scene.repo, "s1");
    scene.world.append(&log, &lines, 0);
    scene.service.step();
    assert_eq!(scene.service.snapshot().sessions.len(), 1);
    assert_eq!(scene.world.fake.state().sounds, 0);

    // 分岐した先で本当に終われば、知らせる。
    let next = claude::prompt(0, &scene.repo, "s1", "続けて");
    scene.world.append(&log, &[next], 0);
    scene.service.step();
    scene.end("s1");
    assert_eq!(scene.world.fake.state().sounds, 1);
}

/// T3 Code のサイドチャットは、返事が終わっても知らせない。
#[test]
fn a_side_chat_ends_without_a_sound() {
    let scene = scene();
    let db = t3_database(&scene);
    let mark = "UPDATE orchestration_v2_projection_threads
         SET payload_json = '{\"lineage\":{\"sideChat\":true}}' WHERE thread_id = 'a'";
    db.execute(mark, []).unwrap();
    scene.begin("s1", "cli");
    scene.end("s1");
    assert_eq!(scene.world.fake.state().sounds, 0);
    assert_eq!(unnoticed(&scene.service), (0, vec![]));
    scene.begin("s2", "cli");
    scene.end("s2");
    assert_eq!(scene.world.fake.state().sounds, 1);
}

/// 2つのスレッドがある T3 Code の DB。
fn t3_database(scene: &Scene) -> rusqlite::Connection {
    let dir = scene.world.root.join("t3/userdata");
    fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("statev2.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE orchestration_v2_projection_provider_threads (thread_id, updated_at, payload_json);
         CREATE TABLE orchestration_v2_projection_threads (thread_id, title, payload_json);
         CREATE TABLE orchestration_v2_projection_subagents (thread_id, status, started_at, payload_json);
         INSERT INTO orchestration_v2_projection_provider_threads VALUES
           ('a', '1', '{\"nativeThreadRef\":{\"nativeId\":\"s1\"}}'),
           ('b', '1', '{\"nativeThreadRef\":{\"nativeId\":\"s2\"}}');
         INSERT INTO orchestration_v2_projection_threads VALUES ('a', 'A', '{}'), ('b', 'B', '{}');",
    )
    .unwrap();
    db
}

/// 応答が終わっても、裏の処理の結果を待って再開するスレッドは、まだ完了ではない。
#[test]
fn a_thread_waiting_for_its_background_work_is_still_running() {
    let scene = scene();
    let db = t3_database(&scene);
    let wait = |tasks: &str| {
        std::thread::sleep(Duration::from_millis(20));
        let sql = "UPDATE orchestration_v2_projection_provider_threads SET payload_json =
             json_set(payload_json, '$.pendingBackgroundTasks', json(?1)) WHERE thread_id = 'a'";
        db.execute(sql, [tasks]).unwrap();
        scene.service.step();
    };
    scene.begin("s1", "cli");
    wait(r#"[{"kind":"command","awaited":true}]"#);
    scene.end("s1");
    assert_eq!(scene.status(), Status::Running);
    assert_eq!(scene.notified(), 0);
    assert_eq!(unnoticed(&scene.service).0, 0);

    // 利用者を待っているときは、入力待ちとして知らせる。
    wait(r#"[{"kind":"command","awaited":true,"needsUserAction":true}]"#);
    assert_eq!(scene.status(), Status::Waiting);

    // 動かしたままの処理は、完了を止めない。
    wait(r#"[{"kind":"command"}]"#);
    assert_eq!(scene.status(), Status::Completed);
}

/// Codex は許可を求めたことをログに書かないので、T3 Code の記録で知る。
#[test]
fn a_codex_thread_asking_for_permission_in_t3_code_is_reported() {
    let scene = scene();
    let db = t3_database(&scene);
    db.execute_batch(
        "CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id, status, created_at);",
    )
    .unwrap();
    let native = json!({"nativeThreadRef": {"nativeId": A}}).to_string();
    let link = "UPDATE orchestration_v2_projection_provider_threads
         SET payload_json = ?1 WHERE thread_id = 'a'";
    db.execute(link, [native]).unwrap();
    let step = |sql: &str| {
        std::thread::sleep(Duration::from_millis(20));
        db.execute_batch(sql).unwrap();
        scene.service.step();
        (scene.status(), scene.notified())
    };
    scene.start_codex(51, 10 * MINUTE, &["codex", "app-server"]);
    let lines = codex::start(MINUTE, A, &scene.repo, "T3 Code", "公開して");
    scene.world.append(&scene.world.codex_log(A), &lines, 0);
    scene.service.step();
    assert_eq!((scene.status(), scene.notified()), (Status::Running, 0));

    // 求めてから5秒を過ぎたものだけを知らせる。
    let ask = |seconds: i64| {
        format!(
            "INSERT INTO orchestration_v2_projection_runtime_requests VALUES
               ('a', 'pending', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-{seconds} seconds'))"
        )
    };
    let answer = "UPDATE orchestration_v2_projection_runtime_requests SET status = 'resolved'";
    assert_eq!(step(&ask(0)), (Status::Waiting, 0));
    assert_eq!(step(answer), (Status::Running, 0));
    assert_eq!(step(&ask(9)), (Status::Waiting, 1));
    assert_eq!(step(""), (Status::Waiting, 1));
    let heading = scene.world.fake.state().notified[0].clone();
    assert!(format!("{heading:?}").contains("入力待ち"), "{heading:?}");
    assert_eq!(step(answer), (Status::Running, 1));

    // 設定で止められる。
    let mut settings = scene.service.settings();
    settings.notify_waiting = false;
    scene.service.update_settings(settings).unwrap();
    assert_eq!(step(&ask(7)), (Status::Waiting, 1));
}

/// 終わったセッションでも、動いていた cmux の画面を開く。
#[test]
fn a_session_in_cmux_opens_its_surface() {
    let scene = scene();
    let home = scene.world.homes().cmux;
    fs::create_dir_all(&home).unwrap();
    let pid = 100 + u32::from(b'1');
    let records =
        json!({"sessions": {"s1": {"workspaceId": "W-1", "surfaceId": "S/1", "pid": pid}}});
    fs::write(home.join("claude-hook-sessions.json"), records.to_string()).unwrap();
    scene.begin("s1", "cli");
    scene.world.fake.state().processes.remove(&pid);
    scene.end("s1");

    scene.service.open_session("claude-code:s1").unwrap();
    let url = Destination::Url("cmux://workspace/W-1/surface/S%2F1".into());
    assert_eq!(scene.world.fake.state().opened, [url]);
}

/// 動いている間は、続きから開かない。同じ会話を2つの CLI が書くことになる。
#[test]
fn an_ended_cli_session_is_resumed_in_a_terminal_once() {
    let scene = scene();
    let id = "claude-code:s1";
    let pid = 100 + u32::from(b'1');
    scene.begin("s1", "cli");
    scene.end("s1");
    // tmux の中などで、動いているがターミナルは分からない。
    assert_eq!(scene.service.open_session(id), Err(Error::NotFound));

    scene.world.fake.state().processes.remove(&pid);
    scene.service.step();
    scene.service.open_session(id).unwrap();
    scene.service.open_session(id).unwrap();
    let data = scene.world.homes().claude;
    let data = format!("CLAUDE_CONFIG_DIR={}", data.display());
    let command = ["env", &data, "claude", "--resume", "s1"].map(str::to_owned);
    let resumed = Destination::Run {
        folder: scene.repo.clone(),
        command: command.into(),
    };
    assert_eq!(scene.world.fake.state().opened, [resumed]);
}

/// Grok は、会話を開いたままにするプロセスがなければ終わっている。
#[test]
fn an_ended_grok_session_is_resumed_in_its_folder() {
    let scene = scene();
    grok::finished(
        &scene.world,
        &scene.repo,
        "g1",
        20 * MINUTE,
        "調査",
        "終わり",
    );
    scene
        .world
        .fake
        .start(30, 1, now() - 30 * MINUTE, &["grok"]);
    let hold = |ids: &[&str]| {
        let ids = ids.iter().map(|id| (*id).to_owned()).collect();
        let mut state = scene.world.fake.state();
        state.processes.get_mut(&30).unwrap().conversations = ids;
    };
    hold(&["g1"]);
    scene.service.step();
    assert_eq!(scene.pid("g1"), Some(30));
    assert_eq!(scene.service.open_session("grok:g1"), Err(Error::NotFound));

    hold(&["g2"]);
    scene.service.step();
    scene.service.open_session("grok:g1").unwrap();
    let data = format!("GROK_HOME={}", scene.world.homes().grok.display());
    let command = ["env", &data, "grok", "--resume", "g1"].map(str::to_owned);
    let resumed = Destination::Run {
        folder: scene.repo.clone(),
        command: command.into(),
    };
    assert_eq!(scene.world.fake.state().opened, [resumed]);
}

/// 開いた CLI は、次に書くまで会話と結び付かない。それでも、もう1つ開かずにその端末を前に出す。
#[test]
fn a_resumed_codex_session_brings_its_terminal_to_the_front() {
    let scene = scene();
    // サーバーが常駐していると、終わっていても「不明」になる。
    scene.start_codex(50, 60 * MINUTE, &["codex", "app-server"]);
    scene.finished_codex("c1", 30 * MINUTE, 20 * MINUTE, "codex-tui");
    scene.service.step();
    let session = scene.service.snapshot().sessions[0].clone();
    assert_eq!(session.process.state, ProcessState::Unknown);

    // ほかの会話を動かしている CLI なら、この会話も開いているかもしれない。
    scene.start_codex(60, 40 * MINUTE, &["codex"]);
    let opened = scene.service.open_session(&session.id);
    assert_eq!(opened, Err(Error::NotFound));
    scene.world.fake.state().processes.remove(&60);

    scene.service.open_session(&session.id).unwrap();
    assert!(matches!(
        &scene.world.fake.state().opened[..],
        [Destination::Run { folder, command }]
            if *folder == scene.repo && command.ends_with(&["codex", "resume", "c1"].map(str::to_owned))
    ));

    scene.start_codex(70, 0, &["codex", "resume", "c1"]);
    let terminal = "/System/Applications/Utilities/Terminal.app";
    let program = format!("{terminal}/Contents/MacOS/Terminal");
    scene.world.fake.start(80, 1, now(), &[&program]);
    scene
        .world
        .fake
        .state()
        .processes
        .get_mut(&70)
        .unwrap()
        .parent = Some(80);
    scene.service.open_session(&session.id).unwrap();
    let opened = scene.world.fake.state().opened.clone();
    assert_eq!(opened[1..], [Destination::AppAt(terminal.into())]);
}

/// Herdr では画面を切り替えたうえで、それを表示しているターミナルを前に出す。
#[test]
fn a_session_in_herdr_opens_its_pane_and_the_terminal() {
    let scene = scene();
    let pid = 100 + u32::from(b'1');
    scene.begin("s1", "cli");
    {
        let mut state = scene.world.fake.state();
        state.processes.get_mut(&pid).unwrap().parent = Some(50);
        let mut add = |pid, parent, name: &str, args: &[&str]| {
            let process = ProcessInfo {
                pid,
                parent: Some(parent),
                name: name.into(),
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                ..ProcessInfo::default()
            };
            state.processes.insert(pid, process);
        };
        add(50, 40, "zsh", &["-zsh"]);
        // つなぎ直した後は、サーバーの親がターミナルではなくなる。
        add(40, 1, "herdr", &["herdr", "server"]);
        add(70, 60, "herdr", &["herdr"]);
        add(
            60,
            1,
            "ghostty",
            &["/Applications/Ghostty.app/Contents/MacOS/ghostty"],
        );
    }
    scene.service.step();
    assert_eq!(scene.service.snapshot().sessions[0].origin, Origin::Herdr);

    scene.service.open_session("claude-code:s1").unwrap();
    let opened = [
        Destination::HerdrPane(vec![50, 40]),
        Destination::AppAt("/Applications/Ghostty.app".into()),
    ];
    assert_eq!(scene.world.fake.state().opened, opened);
}

#[test]
fn a_session_of_antigravity_opens_the_app() {
    let scene = scene();
    let folder = scene.world.root.join("gemini/antigravity/brain/c1");
    let log = folder.join(".system_generated/logs/transcript.jsonl");
    let prompt = json!({"type": "USER_INPUT", "status": "DONE", "created_at": ago(90 * MINUTE), "content": "直して"});
    scene.world.append(&log, &[prompt], 60 * MINUTE);
    scene.service.step();
    let session = scene.service.snapshot().sessions[0].clone();
    assert_eq!(
        (session.id.as_str(), session.origin),
        ("agy:c1", Origin::Antigravity)
    );
    scene.service.open_session(&session.id).unwrap();
    let app = Destination::App("com.google.antigravity");
    assert_eq!(scene.world.fake.state().opened, [app]);
}

/// アプリでプロジェクトを選ばずに始めると、フォルダは記録されない。読めなかったときとは区別する。
#[test]
fn a_conversation_outside_projects_is_told_from_an_unknown_place() {
    let scene = scene();
    scene.service.step();
    let app = scene.world.root.join("gemini/antigravity");
    for id in [A, B] {
        agy::finished(&scene.world, &app, &scene.repo, id, 0, "");
    }
    let list = Connection::open(app.join("conversation_summaries.db")).unwrap();
    list.execute_batch("UPDATE conversation_summaries SET workspace_uris = ''")
        .unwrap();
    let query = "UPDATE conversation_summaries SET project_id = 'outside-of-project'
                 WHERE conversation_id = ?";
    list.execute(query, [A]).unwrap();
    scene.service.step();
    for session in &scene.service.snapshot().sessions {
        assert_eq!((&session.cwd, session.project.as_str()), (&None, ""));
        assert_eq!(session.has_no_project, session.session_id == A);
    }
    assert_eq!(scene.service.snapshot().sessions.len(), 2);

    // 通知の題名でも見分ける。
    let notified = scene.world.fake.state().notified.clone();
    let titles = notified
        .iter()
        .map(|(title, _)| title.replace('\u{200b}', ""));
    let mut titles: Vec<_> = titles.collect();
    titles.sort();
    assert_eq!(titles, ["完了 | プロジェクトなし", "完了 | （場所不明）"]);
}

/// OpenCode の画面を閉じても、会話を動かすサーバーは残る。
#[test]
fn an_opencode_session_is_opened_again_unless_its_screen_is_open() {
    let scene = scene();
    let folder = scene.world.homes().opencode;
    fs::create_dir_all(&folder).unwrap();
    let at = now() - 20 * MINUTE;
    let db = Connection::open(folder.join("opencode.db")).unwrap();
    db.execute_batch(&format!(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE session_v2 (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
           time_updated INTEGER, time_busy INTEGER, time_idle INTEGER, idle_outcome TEXT,
           time_compacting INTEGER, time_archived INTEGER);
         CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, seq INTEGER,
           time_created INTEGER, time_updated INTEGER, data TEXT);
         CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT,
           time_created INTEGER, time_updated INTEGER, data TEXT);
         INSERT INTO session_v2 VALUES ('ses_1', NULL, '{}', '調査', {at}, {}, {at}, 'succeeded',
           NULL, NULL);",
        scene.repo.display(),
        at - MINUTE,
    ))
    .unwrap();
    let start = |pid, minutes, args: &[&str]| {
        scene
            .world
            .fake
            .start(pid, 1, now() - minutes * MINUTE, args);
    };
    start(30, 40, &["opencode", "serve", "--service"]);
    let mut state = scene.world.fake.state();
    let database = folder.join("opencode.db").display().to_string();
    state.processes.get_mut(&30).unwrap().conversations = vec![database];
    drop(state);
    scene.service.step();
    let id = "opencode:ses_1";
    let resumed = Destination::Run {
        folder: scene.repo.clone(),
        command: ["opencode", "--session", "ses_1"].map(str::to_owned).into(),
    };
    scene.service.open_session(id).unwrap();
    assert_eq!(scene.world.fake.state().opened, [resumed]);

    // 同じフォルダで画面を開いていれば、その端末を前に出す。
    let app = "/Applications/Ghostty.app";
    start(40, 60, &[&format!("{app}/Contents/MacOS/ghostty")]);
    scene
        .world
        .fake
        .start(41, 40, now() - 50 * MINUTE, &["opencode"]);
    let mut state = scene.world.fake.state();
    state.processes.get_mut(&41).unwrap().cwd = Some(scene.repo.clone());
    drop(state);
    scene.service.step();
    scene.service.open_session(id).unwrap();
    let opened = scene.world.fake.state().opened[1..].to_vec();
    assert_eq!(opened, [Destination::AppAt(app.into())]);

    // 画面が開いている間は、一覧からも削除できない。
    let plan = || scene.service.plan_conversation(id).unwrap();
    assert_eq!(plan().in_use, [(InUse::Unknown, 1)]);
    scene.world.fake.state().exit(41);
    let done = scene.service.cleanup(plan().plan_id).unwrap();
    assert_eq!((done.moved, done.failed), (1, 0));
    assert_eq!(scene.world.fake.state().forgotten, ["ses_1"]);
    let sessions = &scene.service.snapshot().sessions;
    assert!(sessions.iter().all(|session| session.id != id));
    assert!(folder.join("opencode.db").exists());
}
