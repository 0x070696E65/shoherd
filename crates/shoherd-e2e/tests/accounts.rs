//! 同じツールを、保存先を分けて2つのアカウントで使うとき。

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::json;
use shoherd_core::{DiskView, Harness, Status};
use shoherd_e2e::world::{MINUTE, World, claude, codex, now};
use shoherd_service::{
    DesignError, Destination, Effort, Error, LoginResult, Maker, Service, Settings,
};

const A: &str = "00000000-0000-0000-0000-00000000000a";
const B: &str = "00000000-0000-0000-0000-00000000000b";

struct Scene {
    world: World,
    service: Service,
    repo: PathBuf,
    /// 加えたアカウントの保存先
    claude: PathBuf,
    codex: PathBuf,
    _dir: tempfile::TempDir,
}

/// ふだんのアカウントで A を、加えたアカウントで B を終えている。
fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let service = world.service("ja", Duration::from_millis(300), false);
    let repo = world.repo("app");
    let (claude, codex) = (
        world.root.join("claude-work"),
        world.root.join("codex-work"),
    );
    for (id, home) in [(A, "claude"), (B, "claude-work")] {
        let log = world.claude_log(&repo, id);
        let log = world
            .root
            .join(home)
            .join(log.strip_prefix(world.root.join("claude")).unwrap());
        let lines = [
            claude::prompt(61 * MINUTE, &repo, id, "直して"),
            claude::reply(60 * MINUTE, "直しました。"),
        ];
        world.append(&log, &lines, 60 * MINUTE);
        fs::create_dir_all(world.root.join(home).join("sessions")).unwrap();
    }
    let settings = Settings {
        claude_others: vec![claude.clone(), claude.clone(), "relative".into()],
        codex_others: vec![codex.clone()],
        ..service.settings()
    };
    service.update_settings(settings).unwrap();
    service.step();
    Scene {
        world,
        service,
        repo,
        claude,
        codex,
        _dir: dir,
    }
}

impl Scene {
    fn listed(&self) -> Vec<String> {
        let snapshot = self.service.snapshot();
        let ids = snapshot.sessions.iter().map(|one| one.session_id.clone());
        let mut ids: Vec<_> = ids.collect();
        ids.sort();
        ids
    }

    fn write_codex(&self, home: &str, id: &str) {
        let path = self.world.codex_log(id);
        let path = path.strip_prefix(self.world.root.join("codex")).unwrap();
        let mut lines = codex::start(61 * MINUTE, id, &self.repo, "codex-tui", "直して");
        lines.push(codex::complete(60 * MINUTE, "直しました。"));
        let path = self.world.root.join(home).join(path);
        self.world.append(&path, &lines, 60 * MINUTE);
    }
}

#[test]
fn sessions_of_every_account_are_watched() {
    let scene = scene();
    assert_eq!(scene.service.settings().claude_others.len(), 1);
    assert_eq!(scene.listed(), [A, B]);

    // 加えたほうで動いているものも、進行中になる。
    let record = json!({"pid": 10, "sessionId": B, "startedAt": now() - MINUTE, "status": "busy"});
    fs::write(scene.claude.join("sessions/10.json"), record.to_string()).unwrap();
    scene.world.fake.start(10, 1, now() - MINUTE, &["claude"]);
    let folder = scene.world.claude_log(&scene.repo, B);
    let folder = folder
        .strip_prefix(scene.world.root.join("claude"))
        .unwrap();
    let prompt = claude::prompt(0, &scene.repo, B, "続けて");
    scene.world.append(&scene.claude.join(folder), &[prompt], 0);
    scene.service.step();
    let snapshot = scene.service.snapshot();
    let found = snapshot.sessions.iter().find(|one| one.session_id == B);
    assert_eq!(found.unwrap().status, Status::Running);

    // 保存先が外れても、ふだんのアカウントの監視は続く。
    fs::remove_dir_all(&scene.claude).unwrap();
    scene.service.step();
    assert_eq!(scene.listed(), [A]);
}

#[test]
fn a_conversation_kept_in_both_places_is_listed_once() {
    let scene = scene();
    scene.write_codex("codex", A);
    scene.write_codex("codex-work", A);
    scene.service.step();
    let snapshot = scene.service.snapshot();
    let codex = |one: &&shoherd_core::Session| one.harness == Harness::Codex;
    assert_eq!(snapshot.sessions.iter().filter(codex).count(), 1);
}

#[test]
fn history_and_memory_of_every_account_are_measured_and_can_be_moved() {
    let scene = scene();
    scene.write_codex("codex", A);
    scene.write_codex("codex-work", A);
    let note = scene.codex.join("memories/note.md");
    scene.world.write(&note, "x", MINUTE);

    let memory = scene.service.measure(DiskView::Memory);
    assert!(
        memory
            .entries
            .iter()
            .any(|one| one.location == scene.codex.join("memories"))
    );

    let history = scene.service.measure(DiskView::History);
    assert_eq!(history.entries.len(), 4);
    let mut ids: Vec<_> = history.entries.iter().map(|one| &one.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4);

    // 写した会話でも、選んだほうだけを移す。
    for home in [&scene.codex, &scene.claude] {
        let mut entries = history.entries.iter();
        let entry = entries.find(|one| one.location.starts_with(home)).unwrap();
        let plan = scene
            .service
            .plan_cleanup(DiskView::History, &entry.id, None)
            .unwrap();
        let result = scene.service.cleanup(plan.plan_id).unwrap();
        assert_eq!(result.moved, 1, "{plan:?} {result:?}");
        let trashed = scene.world.fake.state().trashed.last().unwrap().clone();
        assert!(trashed.starts_with(home), "{trashed:?}");
    }
    assert!(scene.world.codex_log(A).exists());
}

#[test]
fn a_session_is_resumed_with_its_own_account() {
    let scene = scene();
    let settings = Settings {
        claude_command: Some("/opt/claude".into()),
        ..scene.service.settings()
    };
    scene.service.update_settings(settings).unwrap();
    scene
        .service
        .open_session(&format!("claude-code:{B}"))
        .unwrap();
    let data = format!("CLAUDE_CONFIG_DIR={}", scene.claude.display());
    let opened = Destination::Run {
        folder: scene.repo.clone(),
        command: ["env", &data, "/opt/claude", "--resume", B]
            .map(str::to_owned)
            .into(),
    };
    assert_eq!(scene.world.fake.state().opened, [opened]);
}

#[test]
fn a_design_is_asked_with_the_chosen_account_model_and_effort() {
    let scene = scene();
    scene.world.fake.state().answer = Some(json!({"name": "鐘", "notes": [
        {"wave": "sine", "frequency": 440, "endFrequency": 440, "start": 0, "duration": 0.3,
         "attack": 0.01, "volume": 1},
    ]}));
    let maker = Maker {
        harness: Harness::ClaudeCode,
        home: Some(scene.claude.clone()),
        model: Some("claude-opus-5-6".into()),
        effort: Some(Effort::High),
    };
    let made = scene.service.create_sound(&maker, "鐘").unwrap();
    assert_eq!(made.model.as_deref(), Some("claude-opus-5-6"));
    let (tool, choice) = scene.world.fake.state().asked_to.clone().unwrap();
    assert_eq!(tool.home, Some(scene.claude.clone()));
    assert_eq!(choice.effort, Some(Effort::High));

    // 設定にない場所、引数に見えるモデル、頼めないツールには頼まない。
    let refused = Err(Error::Sound(DesignError::Refused));
    for maker in [
        Maker {
            home: Some("/other".into()),
            ..maker.clone()
        },
        Maker {
            model: Some("--dangerous".into()),
            ..maker.clone()
        },
        Maker {
            harness: Harness::Grok,
            home: None,
            ..maker
        },
    ] {
        assert_eq!(scene.service.create_sound(&maker, "鐘"), refused);
    }
    assert_eq!(scene.world.fake.state().asked.len(), 1);
}

#[test]
fn providers_show_every_account_and_do_not_make_missing_folders() {
    let scene = scene();
    let all = scene.service.providers();
    let shown: Vec<_> = all
        .iter()
        .map(|one| (one.harness, one.home.is_some()))
        .collect();
    assert_eq!(
        shown,
        [
            (Harness::ClaudeCode, false),
            (Harness::ClaudeCode, true),
            (Harness::Codex, false),
            (Harness::Codex, true),
            (Harness::Agy, false),
            (Harness::Grok, false),
            (Harness::OpenCode, false),
        ]
    );
    // まだない場所では、ツールを動かさない。
    assert!(!all[3].exists && all[3].models.is_empty());
    assert_eq!(all[3].signed_in, Some(false));
    assert!(!scene.codex.exists());
    assert_eq!(all[2].signed_in, Some(false));
    assert!(!all[5].installed && !all[6].installed);
    assert!(!all[6].can_create);
}

#[test]
fn an_added_account_can_be_signed_in_through_the_browser() {
    let scene = scene();
    let fake = &scene.world.fake;
    let login = |home| scene.service.login(Harness::Codex, home);
    // 設定にない場所と、まだない場所では始めず、フォルダも作らない。
    assert_eq!(login(Some(Path::new("/other"))), Err(Error::NotFound));
    assert_eq!(login(Some(&scene.codex)), Err(Error::NotFound));
    assert_eq!(
        scene.service.login(Harness::Grok, None),
        Err(Error::NotFound)
    );
    assert!(!scene.codex.exists() && fake.state().logins.is_empty());

    fs::create_dir(&scene.codex).unwrap();
    let signed_in = || {
        let all = scene.service.providers();
        let codex = all.iter().filter(|one| one.harness == Harness::Codex);
        codex.map(|one| one.signed_in).collect::<Vec<_>>()
    };
    fake.state().login_result = Some(false);
    assert_eq!(login(Some(&scene.codex)), Ok(LoginResult::Failed));
    assert_eq!(signed_in(), [Some(false), Some(false)]);
    fake.state().login_result = Some(true);
    assert_eq!(login(Some(&scene.codex)), Ok(LoginResult::SignedIn));
    assert_eq!(signed_in(), [Some(false), Some(true)]);
    assert_eq!(fake.state().logins[1].home, Some(scene.codex.clone()));

    // ログアウトは、そのアカウントだけにする。
    let logout = |home| scene.service.logout(Harness::Codex, home);
    assert_eq!(logout(Some(Path::new("/other"))), Err(Error::NotFound));
    assert_eq!(logout(Some(&scene.codex)), Ok(true));
    assert_eq!(signed_in(), [Some(false), Some(false)]);
    assert_eq!(logout(Some(&scene.codex)), Ok(false));

    // ブラウザに出たコードを渡しても終わる。写したときの改行は除く。
    let enter = |code| {
        let home = Some(scene.codex.as_path());
        scene.service.enter_login_code(Harness::Codex, home, code)
    };
    assert_eq!(enter("good-1"), Err(Error::NotFound));
    thread::scope(|scope| {
        let waiting = scope.spawn(|| login(Some(&scene.codex)));
        while fake.state().waiting_logins == 0 {
            thread::sleep(Duration::from_millis(5));
        }
        // 始めた直後は、まだ受け付けていないことがある。
        while enter(" good-\n1\n") == Err(Error::NotFound) {}
        assert_eq!(waiting.join().unwrap(), Ok(LoginResult::SignedIn));
    });
    assert_eq!(fake.state().login_codes, ["good-1"]);

    // やめるか、アプリを終えると、待っているものは残らない。
    let stops: [&dyn Fn(); 2] = [&|| scene.service.cancel_login(Harness::Codex), &|| {
        scene.service.cancel_all_logins()
    }];
    for stop in stops {
        thread::scope(|scope| {
            let waiting = scope.spawn(|| scene.service.login(Harness::Codex, None));
            while fake.state().waiting_logins == 0 {
                thread::sleep(Duration::from_millis(5));
            }
            stop();
            assert_eq!(waiting.join().unwrap(), Ok(LoginResult::Cancelled));
        });
        assert_eq!(fake.state().waiting_logins, 0);
    }

    let service = scene.world.service("ja", Duration::ZERO, true);
    assert_eq!(service.login(Harness::Codex, None), Err(Error::ReadOnly));
    assert_eq!(service.logout(Harness::Codex, None), Err(Error::ReadOnly));
}

/// どの会社につなぐかを選ぶので、ターミナルで進める。
#[test]
fn opencode_is_signed_in_from_the_terminal() {
    let scene = scene();
    let fake = &scene.world.fake;
    fake.state().has_all = true;
    let signed_in = || {
        let all = scene.service.providers();
        let found = all.iter().find(|one| one.harness == Harness::OpenCode);
        found.and_then(|one| one.signed_in)
    };
    let login = || scene.service.login(Harness::OpenCode, None);
    let opened = || fake.state().opened.len();
    let wait_for = |count| {
        while opened() < count {
            thread::sleep(Duration::from_millis(5));
        }
    };
    // まだ使っていなければ、DB がない。
    assert_eq!(signed_in(), Some(false));

    // やめると、ターミナルを残して待つのをやめる。
    thread::scope(|scope| {
        let waiting = scope.spawn(login);
        wait_for(1);
        while !waiting.is_finished() {
            scene.service.cancel_login(Harness::OpenCode);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(waiting.join().unwrap(), Ok(LoginResult::Cancelled));
    });

    let folder = scene.world.homes().opencode;
    fs::create_dir_all(&folder).unwrap();
    let db = Connection::open(folder.join("opencode.db")).unwrap();
    // 知らない形の DB では、分からないとする。
    db.execute_batch("CREATE TABLE other (id TEXT);").unwrap();
    assert_eq!(signed_in(), None);
    db.execute_batch("CREATE TABLE credential (id TEXT, value TEXT);")
        .unwrap();
    assert_eq!(signed_in(), Some(false));
    thread::scope(|scope| {
        let waiting = scope.spawn(login);
        wait_for(2);
        assert!(!waiting.is_finished());
        db.execute_batch("INSERT INTO credential VALUES ('a', 'b');")
            .unwrap();
        assert_eq!(waiting.join().unwrap(), Ok(LoginResult::SignedIn));
    });
    assert_eq!(signed_in(), Some(true));
    let Some(Destination::Run { command: ran, .. }) = fake.state().opened.last().cloned() else {
        panic!("ターミナルを開いていない");
    };
    assert_eq!(ran, ["opencode", "auth", "login"]);

    fake.state().cannot_open = true;
    assert_eq!(login(), Err(Error::NotFound));
}
