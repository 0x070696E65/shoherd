//! ゴミ箱に移す対象の選び方と、中止の条件。specs/Trash.tla の条件に対応する。
//!
//! 偽のゴミ箱は、一時フォルダの中で場所を変えるだけで、何も消さない。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use shoherd_adapters::ProcessPlace;
use shoherd_core::{
    CleanupResult, DiskEntry, DiskKind, DiskLock, DiskSource, DiskView, FolderKind, InUse,
};
use shoherd_e2e::world::{MINUTE, World, agy, claude, codex, grok, now, touch};
use shoherd_service::{Destination, DiskPlace, Error, OpenWith, Service};

const OLD: i64 = 60 * MINUTE;

struct Scene {
    world: World,
    service: Service,
    repo: PathBuf,
    _dir: tempfile::TempDir,
}

fn codex_id(number: u32) -> String {
    format!("00000000-0000-0000-0000-{number:012}")
}

/// 1時間前に終わった会話 s1〜s3 がある。
fn scene(read_only: bool) -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let repo = world.repo("app");
    for id in ["s1", "s2", "s3"] {
        let lines = [
            claude::prompt(OLD, &repo, id, "直して"),
            claude::reply(OLD, "直しました。"),
        ];
        world.append(&world.claude_log(&repo, id), &lines, OLD);
    }
    let service = world.service("ja", Duration::ZERO, read_only);
    Scene {
        world,
        service,
        repo,
        _dir: dir,
    }
}

impl Scene {
    fn log(&self, id: &str) -> PathBuf {
        self.world.claude_log(&self.repo, id)
    }

    fn entry(&self, view: DiskView, name: &str) -> DiskEntry {
        let report = self.service.measure(view);
        let found = report
            .entries
            .into_iter()
            .find(|entry| entry.id.contains(name));
        found.unwrap_or_else(|| panic!("{name} がない"))
    }

    fn plan(&self) -> shoherd_core::CleanupPlan {
        let entry = self.entry(DiskView::History, "claude-code");
        self.service
            .plan_cleanup(DiskView::History, &entry.id, None)
            .unwrap()
    }

    /// `cwd` で動く、偽のプロセス。
    fn start(&self, (pid, parent): (u32, u32), command: &[&str], cwd: &Path, program: &Path) {
        self.world.fake.start(pid, parent, now() - OLD, command);
        self.world.fake.state().places.push(ProcessPlace {
            pid,
            cwd: Some(cwd.to_owned()),
            program: Some(program.to_owned()),
            files: Vec::new(),
        });
    }

    /// 最後に始めた、偽のプロセスを終える。
    fn stop(&self, pid: u32) {
        self.world.fake.state().places.pop();
        self.world.fake.state().exit(pid);
    }

    fn listed(&self) -> Vec<String> {
        let snapshot = self.service.snapshot();
        let mut ids: Vec<_> = snapshot
            .sessions
            .iter()
            .map(|session| session.session_id.clone())
            .collect();
        ids.sort();
        ids
    }

    fn trashed(&self) -> usize {
        self.world.fake.state().trashed.len()
    }
}

fn result(moved: usize, failed: usize, skipped: usize) -> CleanupResult {
    CleanupResult {
        aborted: false,
        moved,
        failed,
        skipped,
    }
}

#[test]
fn a_plan_is_used_once_and_moves_a_conversation_with_its_folder() {
    let scene = scene(false);
    let extra = scene
        .log("s1")
        .with_extension("")
        .join("subagents/agent-a.jsonl");
    scene.world.write(&extra, "{}\n", OLD);
    let entry = scene.entry(DiskView::History, "claude-code");
    assert_eq!(entry.count, 3);
    assert_eq!(entry.path.as_deref(), Some(scene.repo.as_path()));

    let plan = scene.plan();
    assert_eq!((plan.count, plan.bytes), (3, entry.bytes));
    assert_eq!(scene.trashed(), 0);
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(3, 0, 0)));
    assert_eq!(scene.trashed(), 4);
    assert!(!extra.exists());
    assert!(
        scene
            .service
            .disk_report(DiskView::History)
            .entries
            .is_empty()
    );
    assert_eq!(scene.service.cleanup(plan.plan_id), Err(Error::NotFound));
}

#[test]
fn nothing_is_moved_when_a_file_changed_after_the_confirmation() {
    let scene = scene(false);
    let plan = scene.plan();
    scene
        .world
        .append(&scene.log("s2"), &[claude::title("変更")], OLD);
    let done = scene.service.cleanup(plan.plan_id).unwrap();
    assert!(done.aborted);
    assert_eq!(scene.trashed(), 0);

    // 圧縮されて名前が変わったときも同じ。
    let plan = scene.plan();
    fs::rename(scene.log("s1"), scene.log("s1").with_extension("jsonl.zst")).unwrap();
    assert!(scene.service.cleanup(plan.plan_id).unwrap().aborted);
    assert_eq!(scene.trashed(), 0);
}

#[test]
fn a_conversation_resumed_after_the_confirmation_is_skipped() {
    let scene = scene(false);
    let plan = scene.plan();
    scene.world.run_claude(10, "s2", now());
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(2, 0, 1)));
    assert!(scene.log("s2").exists());
}

#[test]
fn a_change_between_two_moves_stops_only_that_file() {
    let scene = scene(false);
    let plan = scene.plan();
    let logs = ["s1", "s2", "s3"].map(|id| scene.log(id));
    scene.world.fake.state().after_trash = Some(Box::new(move |_| {
        // 残っているもののうち1つに、書き足しがあった。
        let left = logs.iter().find(|log| log.exists()).unwrap();
        fs::write(left, "{}\n").unwrap();
        touch(left, OLD);
    }));
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(2, 1, 0)));
    assert_eq!(scene.trashed(), 2);
}

#[test]
fn one_failure_does_not_stop_the_rest() {
    let scene = scene(false);
    let plan = scene.plan();
    let blocked = scene.log("s1");
    scene.world.fake.state().untrashable.insert(blocked.clone());
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(2, 1, 0)));
    assert!(blocked.exists());
    assert_eq!(scene.entry(DiskView::History, "claude-code").count, 1);
}

#[test]
fn conversations_in_use_are_left_out_with_a_reason() {
    let scene = scene(false);
    scene.world.run_claude(10, "s1", now());
    // 開いて閉じただけの会話は、更新されたばかりでも移せる。
    touch(&scene.log("s2"), 0);
    let plan = scene.plan();
    assert_eq!((plan.count, plan.in_use), (2, vec![(InUse::Running, 1)]));

    // 記録のフォルダを読めなければ、24時間以内のものは確かめられない。
    fs::rename(
        scene.world.root.join("claude/sessions"),
        scene.world.root.join("claude/hidden"),
    )
    .unwrap();
    let plan = scene.plan();
    assert_eq!((plan.count, plan.in_use), (0, vec![(InUse::Unknown, 3)]));
}

#[test]
fn codex_conversations_newer_than_a_running_codex_are_left_out() {
    let scene = scene(false);
    for (number, age) in [(1, 3 * OLD), (2, OLD)] {
        let id = codex_id(number);
        let mut lines = codex::start(age, &id, &scene.repo, "codex-tui", "直して");
        lines.push(codex::complete(age, "直しました。"));
        scene.world.append(&scene.world.codex_log(&id), &lines, age);
    }
    scene
        .world
        .fake
        .start(30, 1, now() - 2 * OLD, &["codex", "app-server"]);
    let entry = scene.entry(DiskView::History, "codex");
    let plan = scene
        .service
        .plan_cleanup(DiskView::History, &entry.id, None)
        .unwrap();
    assert_eq!((plan.count, plan.in_use), (1, vec![(InUse::Running, 1)]));
}

#[test]
fn memory_is_moved_as_a_whole_folder() {
    let scene = scene(false);
    let memory = scene.log("s1").with_file_name("memory");
    scene.world.write(&memory.join("MEMORY.md"), "x", OLD);
    let entry = scene.entry(DiskView::Memory, "memory");
    let plan = |scene: &Scene| {
        scene
            .service
            .plan_cleanup(DiskView::Memory, &entry.id, None)
    };

    // 確認の後にファイルが増えたら中止する。
    let first = plan(&scene).unwrap();
    scene.world.write(&memory.join("new.md"), "x", OLD);
    assert!(scene.service.cleanup(first.plan_id).unwrap().aborted);

    let second = plan(&scene).unwrap();
    assert_eq!(scene.service.cleanup(second.plan_id), Ok(result(1, 0, 0)));
    assert_eq!(scene.world.fake.state().trashed, [memory]);
    // 会話履歴は残る。
    assert!(scene.log("s1").exists());
}

#[test]
fn a_grok_memory_is_moved_with_everything_in_its_scope() {
    let scene = scene(false);
    let memory = scene.world.homes().grok.join("memory-v2/workspaces/api-1");
    for name in ["topics/a.md", "observations/_inbox/b.md", "index.sqlite"] {
        scene.world.write(&memory.join(name), "x", OLD);
    }
    let entry = scene.entry(DiskView::Memory, "api-1");
    assert_eq!((entry.count, entry.bytes, entry.is_shared), (3, 3, false));
    let place = DiskPlace::Part("topics/a.md".to_owned());
    let view = DiskView::Memory;
    let open = OpenWith::Files;
    scene
        .service
        .open_disk(view, &entry.id, open, &place)
        .unwrap();
    let opened = scene.world.fake.state().opened.pop();
    assert_eq!(
        opened,
        Some(Destination::Reveal(memory.join("topics/a.md")))
    );

    let plan = scene.service.plan_cleanup(view, &entry.id, None).unwrap();
    assert_eq!((plan.count, plan.bytes), (1, 3));
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 0)));
    assert_eq!(scene.world.fake.state().trashed, [memory]);
}

/// OpenCode の会話が2つあり、1つ目にはサブエージェントの会話がある。
fn opencode_scene() -> (Scene, DiskEntry) {
    let scene = scene(false);
    let add = |id, parent, title| scene.world.opencode_history(&scene.repo, id, parent, title);
    add("ses_1", None, "見直して");
    add("ses_1c", Some("ses_1"), "調べる");
    add("ses_2", None, "残す");
    let entry = scene.entry(DiskView::History, "opencode");
    (scene, entry)
}

/// ゴミ箱に移せず元に戻せないので、まとめては消せない。
#[test]
fn opencode_conversations_are_deleted_one_by_one() {
    let (scene, entry) = opencode_scene();
    assert_eq!(entry.lock, Some(DiskLock::OneByOne));
    let mut parts: Vec<_> = entry
        .parts
        .iter()
        .map(|one| (&*one.name, one.title.as_deref()))
        .collect();
    parts.sort_unstable();
    assert_eq!(
        parts,
        [("ses_1", Some("見直して")), ("ses_2", Some("残す"))]
    );

    let view = DiskView::History;
    let whole = scene.service.plan_cleanup(view, &entry.id, None);
    assert_eq!(whole.unwrap_err(), Error::NotFound);
    let place = DiskPlace::Part("ses_1".to_owned());
    let opened = scene
        .service
        .open_disk(view, &entry.id, OpenWith::Files, &place);
    assert_eq!(opened, Err(Error::NotFound));

    let plan = scene.service.plan_cleanup(view, &entry.id, Some("ses_1"));
    let plan = plan.unwrap();
    assert_eq!((plan.count, plan.bytes), (1, 6000));
    assert_eq!(scene.world.fake.state().forgotten, [""; 0]);
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 0)));
    assert_eq!(scene.world.fake.state().forgotten, ["ses_1"]);
    assert_eq!(scene.trashed(), 0);
    let left = scene.service.disk_report(view).entries;
    let left = left.iter().find(|left| left.id == entry.id).unwrap();
    assert_eq!((left.count, &*left.parts[0].name), (1, "ses_2"));
}

#[test]
fn an_opencode_conversation_is_kept_when_it_changed_or_may_be_open() {
    let (scene, entry) = opencode_scene();
    let plan = || {
        let view = DiskView::History;
        let plan = scene.service.plan_cleanup(view, &entry.id, Some("ses_1"));
        plan.unwrap()
    };

    // 確認した後に、本人かサブエージェントの会話が続いた。
    for id in ["ses_1", "ses_1c"] {
        let ready = plan();
        scene.world.opencode_touch(id);
        assert!(scene.service.cleanup(ready.plan_id).unwrap().aborted);
    }

    // どの会話を見ているか分からない画面が開いている。会話を動かすサーバーは、開いたままでよい。
    let bin = Path::new("/usr/bin/opencode");
    scene.start((20, 1), &["opencode", "serve"], &scene.repo, bin);
    let ready = plan();
    assert_eq!(ready.count, 1);
    scene.start((21, 1), &["opencode"], &scene.repo, bin);
    assert_eq!(scene.service.cleanup(ready.plan_id), Ok(result(0, 0, 1)));
    assert_eq!(plan().in_use, vec![(InUse::Unknown, 1)]);
    scene.stop(21);
    scene.start(
        (21, 1),
        &["opencode", "--session", "ses_1"],
        &scene.repo,
        bin,
    );
    assert_eq!(plan().in_use, vec![(InUse::Running, 1)]);
    scene.stop(21);

    scene.world.fake.state().cannot_forget = true;
    assert_eq!(scene.service.cleanup(plan().plan_id), Ok(result(0, 1, 0)));
    assert_eq!(scene.world.fake.state().forgotten, [""; 0]);
}

/// `node_modules` と `dist` を作ったコマンドの記録がある、リポジトリ。
fn made(scene: &Scene) -> PathBuf {
    let repo = scene.world.git("web");
    for name in ["node_modules", "dist"] {
        scene.world.folder(&repo.join(name), 1);
    }
    let lines = claude::command(OLD / 2, 0, &repo);
    scene.world.append(&scene.log("s1"), &lines, OLD);
    repo
}

#[test]
fn a_made_folder_is_moved_only_while_it_is_the_same() {
    let scene = scene(false);
    let repo = made(&scene);
    let plan = |id: &str| {
        scene
            .service
            .plan_cleanup(DiskView::Storage, id, None)
            .unwrap()
    };

    let entry = scene.entry(DiskView::Storage, "web/node_modules");
    assert_eq!((entry.lock, entry.source), (None, DiskSource::ClaudeCode));
    let first = plan(&entry.id);
    assert_eq!((first.count, first.bytes), (1, entry.bytes));
    assert_eq!(scene.service.cleanup(first.plan_id), Ok(result(1, 0, 0)));
    let left = scene.service.disk_report(DiskView::Storage).entries;
    assert!(left.iter().all(|left| left.id != entry.id));

    // 確認した後に、中のファイルが増えた。
    let entry = scene.entry(DiskView::Storage, "web/dist");
    let second = plan(&entry.id);
    scene.world.write(&repo.join("dist/more"), "x", 0);
    assert!(scene.service.cleanup(second.plan_id).unwrap().aborted);

    // 確認した後に、同じ名前の別のフォルダになった。
    let third = plan(&entry.id);
    fs::rename(repo.join("dist"), repo.join("old")).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    scene.world.folder(&repo.join("dist"), 1);
    assert!(scene.service.cleanup(third.plan_id).unwrap().aborted);
    let gone = scene
        .service
        .plan_cleanup(DiskView::Storage, &entry.id, None);
    assert_eq!(gone, Err(Error::NotFound));
    assert_eq!(scene.trashed(), 1);
}

#[test]
fn a_made_folder_is_left_while_a_process_may_use_it() {
    let scene = scene(false);
    let repo = made(&scene);
    let elsewhere = scene.world.root.join("work");
    let entry = scene.entry(DiskView::Storage, "web/node_modules");
    let plan = || {
        scene
            .service
            .plan_cleanup(DiskView::Storage, &entry.id, None)
            .unwrap()
    };
    let bin = Path::new("/usr/bin/a");

    // 開いたままのシェル、ハーネス、MCP サーバーと、別の場所のものは、使っているとは限らない。
    scene.start((20, 1), &["-zsh"], &repo, bin);
    scene.start((21, 20), &["claude"], &repo, bin);
    scene.world.record_claude(21, "other", now() - OLD);
    scene.start((22, 21), &["npm", "exec", "docs-mcp"], &repo, bin);
    scene.start((23, 22), &["node", "server.js"], &repo, bin);
    scene.start((24, 1), &["node", "server.js"], &elsewhere, bin);
    assert_eq!((plan().count, plan().in_use), (1, Vec::new()));

    let folder = repo.join("node_modules");
    let written = format!("--root={}", folder.display());
    let in_use = vec![(InUse::Project, 1)];
    let cases: [(&[&str], &Path, &Path); 5] = [
        (&["node", "server.js"], &repo, bin),
        (&["sh", "watch.sh"], &repo, bin),
        (&["app"], &elsewhere, &folder.join("app")),
        (&["node", &written], &elsewhere, bin),
        (&["mcp", "node_modules/.bin/mcp"], &repo, bin),
    ];
    for (command, cwd, program) in cases {
        scene.start((30, 1), command, cwd, program);
        let found = plan();
        assert_eq!((found.count, &found.in_use), (0, &in_use), "{command:?}");
        scene.stop(30);
    }

    // 確認した後に動き始めたもの。
    let ready = plan();
    scene.start((30, 1), &["node", "server.js"], &repo, bin);
    assert_eq!(scene.service.cleanup(ready.plan_id), Ok(result(0, 0, 1)));
    scene.stop(30);

    // 進行中のセッションは、これからコマンドを動かすかもしれない。
    let lines = [claude::prompt(0, &repo, "other", "直して")];
    let log = scene.world.claude_log(&repo, "other");
    scene.world.append(&log, &lines, 0);
    scene.service.step();
    assert_eq!(plan().in_use, in_use);
    assert_eq!(scene.trashed(), 0);
}

#[test]
fn every_made_folder_can_be_moved() {
    let scene = scene(false);
    let repo = made(&scene);
    // Git が無視していないもの、Git の状態が分からないもの、作業ツリー。
    let (results, modules) = (repo.join("results"), scene.repo.join("node_modules"));
    let tree = scene.world.root.join("work/tree");
    let link = format!("gitdir: {}", repo.join(".git/worktrees/tree").display());
    scene.world.write(&tree.join(".git"), &link, 0);
    scene.world.write(&scene.repo.join("package.json"), "{}", 0);
    for folder in [&results, &modules, &tree] {
        scene.world.folder(folder, 1);
    }
    for (id, cwd) in [("s2", &scene.repo), ("s3", &tree)] {
        let lines = claude::command(OLD / 2, 0, cwd);
        scene.world.append(&scene.log(id), &lines, OLD);
    }

    let cases = [
        ("web/node_modules", FolderKind::Rebuildable),
        ("web/results", FolderKind::Unknown),
        ("app/node_modules", FolderKind::Unknown),
        ("work/tree", FolderKind::Worktree),
    ];
    for (count, (name, kind)) in (1..).zip(cases) {
        let entry = scene.entry(DiskView::Storage, name);
        assert_eq!((entry.folder, entry.lock), (Some(kind), None), "{name}");
        let plan = || {
            scene
                .service
                .plan_cleanup(DiskView::Storage, &entry.id, None)
                .unwrap()
        };
        // 離れた場所のプロセスでも、相対パスで渡されたり、中のファイルを開いていたりする。
        let (work, bin) = (scene.world.root.join("work"), Path::new("/usr/bin/a"));
        let inside = format!("--data={}/a", name.trim_start_matches("work/"));
        for (arg, file) in [
            (&*inside, work.join("other")),
            ("a", entry.location.join("0")),
        ] {
            scene.start((30, 1), &["node", arg], &work, bin);
            scene.world.fake.state().places[0].files.push(file);
            assert_eq!(plan().in_use, [(InUse::Project, 1)], "{name} {arg}");
            scene.stop(30);
        }

        let ready = plan();
        assert_eq!((ready.count, ready.bytes), (1, entry.bytes), "{name}");
        assert_eq!(scene.service.cleanup(ready.plan_id), Ok(result(1, 0, 0)));
        assert_eq!(scene.trashed(), count);
        assert!(!entry.location.exists(), "{name}");
    }
}

#[test]
fn locked_entries_and_unknown_ids_are_refused() {
    let scene = scene(false);
    let codex = scene.world.root.join("codex");
    scene.world.write(&codex.join("logs_2.sqlite"), "x", 0);
    scene.world.write(&codex.join("logs_2.sqlite-wal"), "xx", 0);
    let entries = scene.service.measure(DiskView::Storage).entries;
    let mut entries = entries.iter();
    let database = entries.find(|entry| entry.kind == DiskKind::Sqlite);
    let database = database.unwrap();
    assert_eq!(
        (database.count, database.lock),
        (2, Some(DiskLock::Database))
    );
    let locked = scene
        .service
        .plan_cleanup(DiskView::Storage, &database.id, None);
    assert_eq!(locked, Err(Error::NotFound));
    let made_up = scene
        .service
        .plan_cleanup(DiskView::History, "/etc/passwd", None);
    assert_eq!(made_up, Err(Error::NotFound));
}

#[cfg(unix)]
#[test]
fn a_folder_replaced_by_a_link_is_not_followed() {
    let scene = scene(false);
    let memory = scene.log("s1").with_file_name("memory");
    scene.world.write(&memory.join("MEMORY.md"), "x", OLD);
    let entry = scene.entry(DiskView::Memory, "memory");
    let outside = scene.world.root.join("work/outside");
    fs::rename(&memory, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &memory).unwrap();

    let plan = scene
        .service
        .plan_cleanup(DiskView::Memory, &entry.id, None);
    let plan = plan.unwrap();
    assert_eq!(plan.count, 0);
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(0, 0, 0)));
    assert!(outside.exists());
}

#[test]
fn read_only_mode_refuses_every_step() {
    let scene = scene(true);
    let entry = scene.entry(DiskView::History, "claude-code");
    assert_eq!(
        scene
            .service
            .plan_cleanup(DiskView::History, &entry.id, None),
        Err(Error::ReadOnly)
    );
    assert_eq!(
        scene.service.plan_conversation("claude-code:s1"),
        Err(Error::ReadOnly)
    );
    assert_eq!(scene.service.cleanup(1), Err(Error::ReadOnly));
    assert_eq!(scene.trashed(), 0);
}

/// 一覧に出ている s1〜s3 の1つだけを移す。
#[test]
fn a_session_moves_only_its_own_conversation_and_leaves_the_list() {
    let scene = scene(false);
    let extra = scene.log("s1").with_extension("").join("tool.txt");
    scene.world.write(&extra, "x", OLD);
    scene.service.step();
    assert_eq!(scene.listed(), ["s1", "s2", "s3"]);

    let plan = scene.service.plan_conversation("claude-code:s1").unwrap();
    assert_eq!((plan.count, plan.in_use), (1, vec![]));
    assert_eq!(scene.trashed(), 0);
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 0)));
    assert_eq!(scene.trashed(), 2);
    assert!(!extra.exists());
    // 次の監視を待たずに、一覧からも消える。
    assert_eq!(scene.listed(), ["s2", "s3"]);
    let gone = scene.service.plan_conversation("claude-code:s1");
    assert_eq!(gone, Err(Error::NotFound));
}

#[test]
fn a_codex_session_moves_only_its_own_log() {
    let scene = scene(false);
    for number in [1, 2] {
        let id = codex_id(number);
        let mut lines = codex::start(OLD, &id, &scene.repo, "codex-tui", "直して");
        lines.push(codex::complete(OLD, "直しました。"));
        scene.world.append(&scene.world.codex_log(&id), &lines, OLD);
    }
    scene.service.step();
    let id = format!("codex:{}", codex_id(1));
    let plan = scene.service.plan_conversation(&id).unwrap();
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 0)));
    let moved = scene.world.codex_log(&codex_id(1));
    assert_eq!(scene.world.fake.state().trashed, [moved]);
}

#[test]
fn a_session_in_use_is_not_moved() {
    let scene = scene(false);
    scene.service.step();
    // 確認の前から使われている。
    scene.world.run_claude(10, "s1", now());
    let plan = scene.service.plan_conversation("claude-code:s1").unwrap();
    assert_eq!((plan.count, plan.in_use), (0, vec![(InUse::Running, 1)]));
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(0, 0, 0)));

    // 確認の後に使われ始めた。
    let plan = scene.service.plan_conversation("claude-code:s2").unwrap();
    scene.world.run_claude(11, "s2", now());
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(0, 0, 1)));
    assert_eq!(scene.trashed(), 0);
}

/// T3 Code から動かした agy が、会話を置く場所。
const T3_AGY: &str = "t3/userdata/providers/antigravity/a/antigravity-acp";

fn agy_id(number: u32) -> String {
    format!("00000000-0000-0000-0000-{number:012}")
}

impl Scene {
    /// 終わった agy の会話 `number` を、`app` のフォルダに置く。
    fn agy(&self, app: &str, number: u32, ended: i64, parent: &str) {
        let app = self.world.root.join(app);
        let id = agy_id(number);
        agy::finished(&self.world, &app, &self.repo, &id, ended, parent);
    }

    fn plan_of(&self, harness: &str) -> shoherd_core::CleanupPlan {
        let entry = self.entry(DiskView::History, harness);
        let plan = self
            .service
            .plan_cleanup(DiskView::History, &entry.id, None);
        plan.unwrap()
    }

    /// `pid` のプロセスが、会話を開いたままにしている。
    fn hold(&self, pid: u32, args: &[&str], id: &str) {
        self.world.fake.start(pid, 1, now(), args);
        let mut state = self.world.fake.state();
        state.processes.get_mut(&pid).unwrap().conversations = vec![id.into()];
    }
}

/// CLI と T3 Code のように、別のフォルダにある会話も、1つの行からまとめて移す。
#[test]
fn agy_conversations_in_several_apps_are_moved_together() {
    let scene = scene(false);
    scene.agy("gemini/antigravity-cli", 1, OLD, "");
    scene.agy(T3_AGY, 2, OLD, "");
    let app = scene.world.root.join("gemini/antigravity-cli");
    let other = app.join("implicit/a.pb");
    scene.world.write(&other, "x", OLD);

    let entry = scene.entry(DiskView::History, "agy");
    assert_eq!((entry.count, entry.source), (2, DiskSource::Agy));
    let plan = scene.plan_of("agy");
    assert_eq!((plan.count, plan.bytes), (2, entry.bytes));
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(2, 0, 0)));
    // 1つの会話は、手順の DB、会話ログのフォルダ、注釈に分かれている。
    assert_eq!(scene.trashed(), 6);
    assert!(other.exists());
    // 一覧の DB は、agy だけが書き換える。
    assert!(app.join("conversation_summaries.db").exists());
}

#[test]
fn agy_conversations_in_use_are_left_out() {
    let scene = scene(false);
    let app = "gemini/antigravity-cli";
    scene.agy(app, 1, OLD, "");
    // 2 が始めた 3 だけが、まだ開かれている。
    scene.agy(app, 2, OLD, "");
    scene.agy(app, 3, OLD, &agy_id(2));
    scene.agy(app, 4, MINUTE, "");
    scene.hold(70, &["agy"], &agy_id(3));
    let plan = scene.plan_of("agy");
    assert_eq!((plan.count, plan.in_use), (2, vec![(InUse::Running, 1)]));

    // 確認の後に開かれた。
    scene.hold(71, &["agy"], &agy_id(1));
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 1)));
    assert!(
        scene
            .world
            .fake
            .state()
            .trashed
            .iter()
            .all(|path| path.to_str().unwrap().contains(&agy_id(4)))
    );
}

/// T3 Code のサーバーは、いくつもの会話を扱い、どれを開いているか分からないことがある。
#[test]
fn agy_conversations_written_by_a_running_server_are_left_out() {
    let scene = scene(false);
    scene.agy(T3_AGY, 1, 3 * OLD, "");
    scene.agy(T3_AGY, 2, OLD, "");
    // サーバーとは関係のない会話。
    scene.agy("gemini/antigravity-cli", 3, OLD, "");
    let args = ["agy", "acp"];
    scene.world.fake.start(70, 1, now() - 2 * OLD, &args);
    let plan = scene.plan_of("agy");
    assert_eq!((plan.count, plan.in_use), (2, vec![(InUse::Running, 1)]));
}

#[test]
fn a_session_of_agy_or_grok_moves_only_its_own_conversation() {
    let scene = scene(false);
    scene.agy("gemini/antigravity-cli", 1, OLD, "");
    scene.agy("gemini/antigravity-cli", 2, OLD, "");
    for id in ["g1", "g2"] {
        grok::finished(&scene.world, &scene.repo, id, OLD, "調査", "終わり");
    }
    scene.service.step();
    let id = agy_id(1);
    let plan = scene.service.plan_conversation(&format!("agy:{id}"));
    let plan = plan.unwrap();
    assert_eq!((plan.count, plan.in_use), (1, vec![]));
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 0)));
    assert_eq!(scene.trashed(), 3);
    let moved = |path: &PathBuf| path.to_str().unwrap().contains(&id);
    assert!(scene.world.fake.state().trashed.iter().all(moved));

    let plan = scene.service.plan_conversation("grok:g1").unwrap();
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 0)));
    let grok = scene.world.root.join("grok/sessions/w");
    assert_eq!(scene.world.fake.state().trashed[3..], [grok.join("g1")]);
    assert_eq!(scene.listed(), [&agy_id(2), "g2", "s1", "s2", "s3"]);

    // 残った会話は、会話履歴の行から移せる。開いている間は移さない。
    scene.hold(71, &["grok"], "g2");
    let plan = scene.plan_of("grok");
    assert_eq!((plan.count, plan.in_use), (0, vec![(InUse::Running, 1)]));
    scene.world.fake.state().exit(71);
    let plan = scene.plan_of("grok");
    assert_eq!(scene.service.cleanup(plan.plan_id), Ok(result(1, 0, 0)));
    assert!(!grok.join("g2").exists());
}

/// 会話履歴の行の中から、1つの会話だけを選んで移す。
#[test]
fn one_conversation_is_moved_out_of_a_row() {
    let scene = scene(false);
    let extra = scene.log("s2").with_extension("").join("tool.txt");
    scene.world.write(&extra, "x", OLD);
    scene.world.run_claude(10, "s3", now());
    let memory = scene.log("s1").with_file_name("memory");
    scene.world.write(&memory.join("MEMORY.md"), "x", OLD);

    let entry = scene.entry(DiskView::History, "claude-code");
    assert_eq!(entry.parts.len(), 3);
    assert!(entry.parts.iter().all(|part| part.modified_at.is_some()));
    let plan = |name| {
        let service = &scene.service;
        service.plan_cleanup(DiskView::History, &entry.id, Some(name))
    };
    let done = plan("s2.jsonl").unwrap();
    assert_eq!((done.count, done.in_use), (1, vec![]));
    assert_eq!(scene.service.cleanup(done.plan_id), Ok(result(1, 0, 0)));
    let folder = scene.log("s2").with_extension("");
    let trashed = [scene.log("s2"), folder];
    assert_eq!(scene.world.fake.state().trashed, trashed);
    assert_eq!(scene.entry(DiskView::History, "claude-code").count, 2);

    // 移した後や、使用中のもの、ほかの行にあるものは移せない。
    assert_eq!(plan("s2.jsonl"), Err(Error::NotFound));
    assert_eq!(plan("../s1.jsonl"), Err(Error::NotFound));
    let busy = plan("s3.jsonl").unwrap();
    assert_eq!((busy.count, busy.in_use), (0, vec![(InUse::Running, 1)]));

    // 会話のほかは、内訳の1つだけを移せない。
    let entry = scene.entry(DiskView::Memory, "memory");
    let part = entry.parts[0].name.as_str();
    let service = &scene.service;
    let part = service.plan_cleanup(DiskView::Memory, &entry.id, Some(part));
    assert_eq!(part, Err(Error::NotFound));
    assert!(memory.exists());
}

/// 内訳の名前だけでは、どのフォルダにあるか決まらないことがある。
#[test]
fn a_listed_file_is_opened_where_it_really_is() {
    let scene = scene(false);
    let id = codex_id(1);
    let mut lines = codex::start(OLD, &id, &scene.repo, "codex-tui", "直して");
    lines.push(codex::complete(OLD, "直しました。"));
    let name = format!("rollout-2026-12-24T00-00-00-{id}.jsonl");
    let archived = scene.world.root.join("codex/archived_sessions").join(&name);
    scene.world.append(&archived, &lines, OLD);
    let memory = scene.log("s1").with_file_name("memory").join("MEMORY.md");
    scene.world.write(&memory, "x", OLD);

    let open = |view, harness: &str, name: &str| {
        let entry = scene.entry(view, harness);
        assert!(entry.parts.iter().all(|part| part.editable));
        let place = DiskPlace::Part(name.into());
        let open = |with| scene.service.open_disk(view, &entry.id, with, &place);
        open(OpenWith::Files).and_then(|()| open(OpenWith::Editor))
    };
    open(DiskView::History, "codex", &name).unwrap();
    open(DiskView::History, "claude-code", "s1.jsonl").unwrap();
    open(DiskView::Memory, "memory", "MEMORY.md").unwrap();
    let files = [archived, scene.log("s1"), memory];
    let opened = files.map(|file| [Destination::Reveal(file.clone()), Destination::Text(file)]);
    assert_eq!(scene.world.fake.state().opened, opened.concat());

    // 一覧に出していない名前は開かない。
    let made_up = open(DiskView::Memory, "memory", "../s1.jsonl");
    assert_eq!(made_up, Err(Error::NotFound));
}
