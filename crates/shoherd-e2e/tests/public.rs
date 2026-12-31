//! `shoherd` コマンドと MCP に公開する操作。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use shoherd_core::{DiskView, MarkColor};
use shoherd_e2e::scenario;
use shoherd_e2e::world::{MINUTE, World, claude};
use shoherd_service::{Error, HistoryFilter, OpenWith, Place, PublicApi, Settings};

type Files = BTreeMap<PathBuf, (Vec<u8>, SystemTime)>;

/// `config` のほかの、すべてのファイルの中身と更新時刻。
///
/// SQLite の `-shm` は除く。このテストが同じプロセスで DB を開いていて、読むだけでも印が付く。
/// 別のプロセスの DB を読んでも変わらないことは、shoherd-adapters の t3.rs で確かめている。
fn files_of(world: &World) -> Files {
    fn list(folder: &Path, found: &mut Files) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let about = fs::symlink_metadata(&path).unwrap();
            if about.is_dir() {
                list(&path, found);
            } else if about.is_file() {
                let modified = about.modified().unwrap();
                found.insert(path.clone(), (fs::read(&path).unwrap(), modified));
            }
        }
    }
    let mut found = Files::new();
    list(&world.root, &mut found);
    let config = world.root.join("config");
    found.retain(|path, _| !path.starts_with(&config) && !path.to_string_lossy().ends_with("-shm"));
    found
}

/// 1つのセッションの、読む操作のすべて。
fn read_session(api: &PublicApi, id: &str) {
    api.session(id).unwrap();
    let _ = api.context(id);
    if let Ok(view) = api.network(id, None) {
        for row in &view.rows {
            let place = Place {
                at: row.exchange.at,
                id: row.exchange.id.clone(),
            };
            let _ = api.network_contents(id, &place);
        }
    }
    if let Ok(made) = api.session_files(id) {
        for file in &made.list.parts {
            let _ = api.session_folder(id, Path::new(&file.name));
        }
    }
}

/// 保存されている会話とメモリの、読む操作のすべて。
fn read_stored(api: &PublicApi) {
    let archive = api.archive();
    let all = HistoryFilter {
        limit: usize::MAX,
        ..HistoryFilter::default()
    };
    let history = api.history(&archive, &all);
    assert!(history.count > 5);
    assert_eq!(history.count, history.conversations.len());
    for one in &history.conversations {
        assert_eq!(api.conversation(&archive, &one.id).as_ref(), Ok(one));
        archive.remarks(&one.id).unwrap();
        let _ = archive.context(&one.id);
    }
    let memory = api.disk(DiskView::Memory);
    let files = memory.entries.iter().flat_map(|entry| {
        let parts = entry.parts.iter();
        parts.map(|part| (entry.id.as_str(), part.name.as_str()))
    });
    let texts = files.filter_map(|(id, name)| api.memory_text(id, name).ok());
    assert!(texts.count() > 1);
}

#[test]
fn no_operation_deletes_or_stops_anything() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let _open = scenario::build(&world);
    let before = files_of(&world);
    let processes = world.fake.state().processes.len();
    let api = world.public();

    let sessions = api.refresh().sessions.clone();
    assert!(sessions.len() > 5);
    for session in &sessions {
        read_session(&api, &session.id);
    }
    for view in [DiskView::Storage, DiskView::Memory, DiskView::History] {
        let report = api.disk(view);
        assert!(!report.entries.is_empty());
        for entry in &report.entries {
            let _ = api.disk_folder(&entry.id, "");
        }
    }
    read_stored(&api);
    // 読むだけなら、設定のファイルも作らない。
    assert!(!world.root.join("config").exists());

    for session in &sessions {
        let _ = api.open_session(&session.id);
        for with in [OpenWith::Files, OpenWith::Terminal, OpenWith::Editor] {
            let _ = api.open_workspace(&session.id, with);
        }
        api.set_color(&session.id, Some(MarkColor::Red)).unwrap();
        api.set_excluded(std::slice::from_ref(&session.id), true)
            .unwrap();
    }

    let after = files_of(&world);
    let is_same = |path: &&PathBuf| after.get(*path) == before.get(*path);
    let changed: Vec<_> = before.keys().chain(after.keys()).collect();
    let changed: Vec<_> = changed.into_iter().filter(|path| !is_same(path)).collect();
    assert!(changed.is_empty(), "{changed:?}");
    let state = world.fake.state();
    assert!(!state.opened.is_empty());
    assert_eq!(state.processes.len(), processes);
    assert!(state.signals.is_empty() && state.trashed.is_empty() && state.forgotten.is_empty());
}

#[test]
fn only_a_listed_session_can_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let api = world.public();
    api.refresh();
    assert_eq!(api.context("claude-code:none"), Err(Error::NotFound));
    assert_eq!(api.open_session("claude-code:none"), Err(Error::NotFound));
}

/// specs/Settings.tla の NothingIsLost と AppCatchesUp。
#[test]
fn the_app_and_the_command_keep_the_changes_of_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let repo = world.repo("app");
    let lines = [claude::prompt(MINUTE, &repo, "s1", "直して")];
    world.append(&world.claude_log(&repo, "s1"), &lines, 0);
    let app = world.service("ja", Duration::from_millis(300), false);
    let command = world.public();
    app.step();
    command.refresh();

    let id = "claude-code:s1".to_owned();
    command
        .set_excluded(std::slice::from_ref(&id), true)
        .unwrap();
    command.set_color(&id, Some(MarkColor::Blue)).unwrap();
    // アプリは、次の監視で気づく。
    app.step();
    let shown = &app.snapshot().sessions[0];
    assert_eq!((shown.excluded, shown.color), (true, Some(MarkColor::Blue)));

    let settings = Settings {
        listed_hours: 48,
        ..app.settings()
    };
    app.update_settings(settings).unwrap();
    app.set_excluded(std::slice::from_ref(&id), false).unwrap();
    let seen = &command.refresh().sessions[0];
    assert_eq!((seen.excluded, seen.color), (false, Some(MarkColor::Blue)));
    assert_eq!(command.settings().listed_hours, 48);
}
