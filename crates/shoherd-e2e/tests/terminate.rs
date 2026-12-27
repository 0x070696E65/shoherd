//! 終了の対象の選び方と、中止の条件。specs/Terminate.tla の条件に対応する。
//!
//! シグナルは記録するだけで、本物のプロセスには送らない。

use std::time::Duration;

use shoherd_core::{Status, Summary, TerminateBlock};
use shoherd_e2e::world::{MINUTE, World, claude, codex, now};
use shoherd_service::{Error, Service, TerminateResult};

const ID: &str = "claude-code:s1";
const CODEX: &str = "00000000-0000-0000-0000-000000000001";

struct Scene {
    world: World,
    service: Service,
    started_at: i64,
    _dir: tempfile::TempDir,
}

/// ハーネス（10）が zsh（11）と、その中の node（12）を動かしている。
fn scene(read_only: bool) -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let repo = world.repo("app");
    let started_at = now() - 5 * MINUTE;
    let log = world.claude_log(&repo, "s1");
    let lines = [
        claude::prompt(4 * MINUTE, &repo, "s1", "テストを直して"),
        claude::call(
            3 * MINUTE,
            "Bash",
            &serde_json::json!({"command": "pnpm test"}),
        ),
    ];
    world.append(&log, &lines, 3 * MINUTE);
    world.run_claude(10, "s1", started_at);
    world
        .fake
        .start(11, 10, started_at + MINUTE, &["zsh", "-c", "pnpm test"]);
    world
        .fake
        .start(12, 11, started_at + MINUTE, &["node", "--token", "abc"]);
    let service = world.service("ja", Duration::from_millis(300), read_only);
    service.step();
    Scene {
        world,
        service,
        started_at,
        _dir: dir,
    }
}

fn status(service: &Service) -> Status {
    service.snapshot().sessions[0].status
}

#[test]
fn harness_is_stopped_before_its_children() {
    let scene = scene(false);
    let mut targets = scene.service.terminate_targets(ID).unwrap();
    assert_eq!(targets[0].pid, 10);
    targets.sort_by_key(|target| target.pid);
    assert_eq!(targets[2].command, "node --token ***");

    assert_eq!(
        scene.service.terminate(ID, false),
        Ok(TerminateResult::Ended)
    );
    let signals = scene.world.fake.state().signals.clone();
    assert_eq!(signals[0], (10, false));
    assert_eq!(signals.len(), 3);

    scene.service.step();
    let snapshot = scene.service.snapshot();
    assert_eq!(snapshot.sessions[0].status, Status::Stopped);
    assert_eq!(snapshot.sessions[0].summary, Summary::StoppedByShoherd);
    assert_eq!(
        scene.service.terminate(ID, false),
        Err(Error::Blocked(TerminateBlock::Ended))
    );
}

#[test]
fn survivors_are_offered_for_a_forced_stop() {
    let scene = scene(false);
    scene.world.fake.state().stubborn.insert(12);
    let Ok(TerminateResult::Remaining { targets, .. }) = scene.service.terminate(ID, false) else {
        panic!("残っているはず");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].pid, 12);
    // 強制終了するまで、終わったことにはしない。
    scene.service.step();
    assert_ne!(status(&scene.service), Status::Stopped);

    assert_eq!(
        scene.service.terminate(ID, true),
        Ok(TerminateResult::Ended)
    );
    assert_eq!(scene.world.fake.state().signals.last(), Some(&(12, true)));
    scene.service.step();
    assert_eq!(status(&scene.service), Status::Stopped);
}

#[test]
fn a_reused_pid_is_never_signalled() {
    let scene = scene(false);
    let fake = scene.world.fake.clone();
    // ハーネスが終わった直後に、12 が別のプログラムに使い回された。
    fake.state().after_signal = Some(Box::new(|state| {
        let mut other = state.processes[&12].clone();
        other.started_at = now();
        other.parent = Some(1);
        other.args = vec!["other".into()];
        state.processes.insert(12, other);
    }));
    assert_eq!(
        scene.service.terminate(ID, false),
        Ok(TerminateResult::Ended)
    );
    let state = fake.state();
    assert!(state.signals.iter().all(|(pid, _)| *pid != 12));
    assert!(state.processes.contains_key(&12));
}

#[test]
fn a_harness_that_moved_to_another_session_is_left_alone() {
    let scene = scene(false);
    // 確認画面を開いた後に、`/clear` で別のセッションになった。
    scene.world.record_claude(10, "s2", scene.started_at);
    assert_eq!(
        scene.service.terminate(ID, false),
        Err(Error::Blocked(TerminateBlock::Ended))
    );
    assert!(scene.world.fake.state().signals.is_empty());
}

#[test]
fn a_move_during_the_stop_is_not_reported_as_ended() {
    let scene = scene(false);
    scene.world.fake.state().stubborn.extend([10, 11, 12]);
    let path = scene.world.root.join("claude/sessions/10.json");
    let moved = std::fs::read_to_string(&path).unwrap().replace("s1", "s2");
    scene.world.fake.state().after_signal = Some(Box::new(move |_| {
        std::fs::write(path, moved).unwrap();
    }));
    assert_eq!(
        scene.service.terminate(ID, false),
        Ok(TerminateResult::Unconfirmed)
    );
    assert_eq!(scene.world.fake.state().signals, [(10, false)]);
    scene.service.step();
    assert_ne!(status(&scene.service), Status::Stopped);
}

#[test]
fn children_started_during_the_stop_are_included() {
    let scene = scene(false);
    scene.world.fake.state().after_signal = Some(Box::new(|state| {
        let mut late = state.processes[&12].clone();
        late.pid = 13;
        late.parent = Some(12);
        state.processes.insert(13, late);
        state.stubborn.insert(12);
    }));
    let Ok(TerminateResult::Remaining { targets, .. }) = scene.service.terminate(ID, false) else {
        panic!("残っているはず");
    };
    let mut pids: Vec<_> = targets.iter().map(|target| target.pid).collect();
    pids.sort_unstable();
    assert_eq!(pids, [12, 13]);
    // 1回目に送る対象には入っていないので、まだ送っていない。
    assert!(!scene.world.fake.state().signals.contains(&(13, false)));
}

#[test]
fn read_only_mode_refuses_before_choosing_targets() {
    let scene = scene(true);
    for force in [false, true] {
        assert_eq!(scene.service.terminate(ID, force), Err(Error::ReadOnly));
    }
    assert!(scene.world.fake.state().signals.is_empty());
}

#[test]
fn shared_servers_and_unknown_sessions_are_refused() {
    let scene = scene(false);
    let repo = scene.world.repo("api");
    scene.world.append(
        &scene.world.codex_log(CODEX),
        &codex::start(MINUTE, CODEX, &repo, "Codex Desktop", "直して"),
        0,
    );
    let app = "/Applications/ChatGPT.app/Contents/MacOS/ChatGPT";
    scene.world.fake.start(20, 1, scene.started_at, &[app]);
    scene
        .world
        .fake
        .start(21, 20, scene.started_at, &["codex", "app-server"]);
    scene.service.step();
    assert_eq!(
        scene.service.terminate(&format!("codex:{CODEX}"), false),
        Err(Error::Blocked(TerminateBlock::Shared))
    );
    assert_eq!(
        scene.service.terminate("codex:none", false),
        Err(Error::NotFound)
    );
    assert!(scene.world.fake.state().signals.is_empty());

    // 失敗した後も「終了中」のまま残らない。
    assert_eq!(
        scene.service.terminate(ID, false),
        Ok(TerminateResult::Ended)
    );
}
