//! エージェントが作ったフォルダを探し、ゴミ箱に移してよいかを見分ける。
//!
//! 作ったフォルダの名前は、ログに残らない。コマンドを動かしていた間に、その場所にできたフォルダを、
//! エージェントが作ったとみなす。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use capataz_core::{DiskLock, Harness, Millis};

use crate::commands::{CommandStore, Maker, Timeline, WORKERS};
use crate::discover::to_millis;
use crate::disk::{Size, usage_of};
use crate::git::{is_linked_worktree, worktree_of};

/// 片付ける意味のない、小さなものは出さない。
const SMALLEST: u64 = 1_000_000;
/// この深さまでにリポジトリがあれば、まとめて1つのフォルダとは扱わない。
const DEPTH: usize = 3;

/// コマンドが作り直すフォルダの名前と、作り直す元になるファイル。元はどれか1つが隣にあればよい。
#[rustfmt::skip]
const REBUILT: [(&str, &[&str]); 27] = [
    ("node_modules", NODE), (".next", NODE), (".nuxt", NODE), (".svelte-kit", NODE), (".angular", NODE),
    (".parcel-cache", NODE), (".vite", NODE), (".turbo", &["package.json", "turbo.json"]),
    ("storybook-static", NODE), ("playwright-report", NODE), ("test-results", NODE),
    ("target", &["Cargo.toml", "pom.xml"]),
    ("build", PROJECT), ("dist", PROJECT), ("out", PROJECT), ("coverage", PROJECT),
    (".godot", &["project.godot"]), (".dart_tool", &["pubspec.yaml"]), (".gradle", GRADLE),
    ("Pods", &["Podfile"]), (".build", &["Package.swift"]),
    (".venv", PYTHON), ("venv", PYTHON),
    // Python が、隣に何があっても作る。
    ("__pycache__", &[]), (".pytest_cache", &[]), (".mypy_cache", &[]), (".ruff_cache", &[]),
];
const NODE: &[&str] = &["package.json"];
const PYTHON: &[&str] = &["pyproject.toml", "requirements.txt", "setup.py"];
const GRADLE: &[&str] = &[
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
];
const PROJECT: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pubspec.yaml",
    "build.gradle",
    "build.gradle.kts",
    "CMakeLists.txt",
    "pyproject.toml",
    "setup.py",
];

/// 部品が何万個も入っていて、一部だけを取り出しても意味がないもの。
const PACKAGES: [&str; 3] = ["node_modules", ".venv", "venv"];

/// エージェントが作ったと考えられ、今も残っているフォルダ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeFolder {
    pub harness: Harness,
    /// リンクを解決した場所
    pub path: PathBuf,
    /// 作った会話の作業名
    pub title: Option<String>,
    pub size: Size,
    born_at: Millis,
    /// 作り直す元があるフォルダ。ここでプロセスが動いていれば、使っているかもしれない
    pub project: PathBuf,
    pub lock: Option<DiskLock>,
}

impl MadeFolder {
    /// 調べたときと同じフォルダで、今も移してよいか。
    pub fn is_movable(&self) -> bool {
        self.path.canonicalize().is_ok_and(|real| real == self.path)
            && born_at(&self.path) == Some(self.born_at)
            && lock_of(&self.path, &mut GitFolders::default()).1.is_none()
    }
}

impl CommandStore {
    /// エージェントが作ったフォルダ。`skip` の中は調べない。
    pub fn folders(&self, skip: &[PathBuf]) -> Vec<MadeFolder> {
        let skip = skip.iter().filter_map(|dir| dir.canonicalize().ok());
        let skip: Vec<_> = skip.collect();
        let mut roots: Vec<&Path> = self.places().collect::<HashSet<_>>().into_iter().collect();
        // 外側から順に並ぶので、すでに選んだ場所の中を除ける。
        roots.sort_unstable();
        roots.dedup_by(|root, last| root.starts_with(last));

        let timeline = self.timeline();
        let found = share(&roots, |root| {
            let mut search = Search {
                timeline: &timeline,
                skip: &skip,
                git: GitFolders::default(),
                found: Vec::new(),
            };
            search.look(root);
            search.found
        });
        let found: Vec<_> = found.into_iter().flatten().collect();
        let sizes = share(&found, |folder| usage_of(&folder.path));
        found
            .into_iter()
            .zip(sizes)
            .filter(|(_, size)| size.allocated >= SMALLEST)
            .map(|(folder, size)| MadeFolder { size, ..folder })
            .collect()
    }
}

/// いくつかのスレッドで手分けする。結果は `jobs` と同じ順に並べる。
fn share<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let take = || {
        let index = next.fetch_add(1, Ordering::Relaxed);
        jobs.get(index).map(|job| (index, work(job)))
    };
    let mut done: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|_| scope.spawn(|| std::iter::from_fn(&take).collect::<Vec<_>>()))
            .collect();
        let results = workers.into_iter().map(|worker| worker.join());
        results
            .flat_map(|result| result.expect("途中で止まる処理はない"))
            .collect()
    });
    done.sort_unstable_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

struct Search<'a> {
    timeline: &'a Timeline<'a>,
    skip: &'a [PathBuf],
    git: GitFolders,
    found: Vec<MadeFolder>,
}

impl Search<'_> {
    fn look(&mut self, root: &Path) {
        let mut pending = vec![root.to_owned()];
        while let Some(dir) = pending.pop() {
            if self.skip.contains(&dir) || self.take(&dir) {
                continue;
            }
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                // リンクは `is_dir` にならないので、たどらない。
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) && entry.file_name() != ".git"
                {
                    pending.push(entry.path());
                }
            }
        }
    }

    /// 1つのフォルダとして扱い、中を調べないなら `true`
    fn take(&mut self, dir: &Path) -> bool {
        let maker = born_at(dir).and_then(|born| Some((born, self.timeline.maker(dir, born)?)));
        let Some((born_at, maker)) = maker else {
            let name = dir.file_name().unwrap_or_default();
            return PACKAGES.iter().any(|package| name == *package);
        };
        if dir.join(".git").exists() {
            // リポジトリは成果物なので、その中だけを見る。
            if !is_linked_worktree(dir) {
                return false;
            }
            self.add(
                dir,
                born_at,
                maker,
                (dir.to_owned(), Some(DiskLock::Worktree)),
            );
            return true;
        }
        // Git で管理しているファイルが入っていれば、成果物とみなす。
        if self.git.tracks(dir) == Some(true) {
            return false;
        }
        let kind = lock_of(dir, &mut self.git);
        if kind.1 == Some(DiskLock::NotRebuildable) && holds_repository(dir, DEPTH) {
            return false;
        }
        self.add(dir, born_at, maker, kind);
        true
    }

    fn add(
        &mut self,
        path: &Path,
        born_at: Millis,
        maker: Maker,
        (project, lock): (PathBuf, Option<DiskLock>),
    ) {
        self.found.push(MadeFolder {
            harness: maker.harness,
            path: path.to_owned(),
            title: maker.title.map(str::to_owned),
            size: Size::default(),
            born_at,
            project,
            lock,
        });
    }
}

/// 作られた時刻。取れない環境では、エージェントが作ったか分からない。
fn born_at(path: &Path) -> Option<Millis> {
    let metadata = fs::symlink_metadata(path).ok()?;
    metadata.is_dir().then_some(())?;
    to_millis(metadata.created()).ok()
}

fn holds_repository(dir: &Path, depth: usize) -> bool {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    folders.any(|entry| {
        let path = entry.path();
        path.join(".git").exists() || (depth > 1 && holds_repository(&path, depth - 1))
    })
}

/// 使っているプロセスを探す場所と、移せない理由。
fn lock_of(path: &Path, git: &mut GitFolders) -> (PathBuf, Option<DiskLock>) {
    let Some((project, is_common_name)) = rebuilt_from(path) else {
        return (path.to_owned(), Some(DiskLock::NotRebuildable));
    };
    let is_rebuildable = match git.tracks(path) {
        None => return (project.to_owned(), Some(DiskLock::Unverified)),
        Some(true) => false,
        // Git が無視していないものは、まだ登録していない成果物かもしれない。
        Some(false) => git.ignores(path).unwrap_or(!is_common_name),
    };
    let lock = (!is_rebuildable).then_some(DiskLock::NotRebuildable);
    (project.to_owned(), lock)
}

/// コマンドで作り直せるフォルダか、その中なら、作り直す元があるフォルダと、人も付けそうな名前か。
fn rebuilt_from(path: &Path) -> Option<(&Path, bool)> {
    path.ancestors().find_map(|dir| {
        let (name, parent) = (dir.file_name()?, dir.parent()?);
        let (_, sources) = REBUILT.iter().find(|(known, _)| name == *known)?;
        let has = |file: &&str| parent.join(file).is_file();
        // Godot では決まった書き出し先がなく、同じ名前のフォルダに素材や動画も置く。
        let is_common_name = *sources == PROJECT;
        if is_common_name && has(&"project.godot") {
            return None;
        }
        (sources.is_empty() || sources.iter().any(has)).then_some((parent, is_common_name))
    })
}

/// ファイルの実体（デバイスと inode）。
///
/// macOS では、大文字と小文字や濁点の表し方が違う名前でも同じ場所を指すため、名前では比べない。
type FileId = (u64, u64);

/// Git で管理しているファイルが入っているフォルダ。
#[derive(Default)]
struct GitFolders {
    roots: HashMap<PathBuf, Option<PathBuf>>,
    folders: HashMap<PathBuf, Option<HashSet<FileId>>>,
}

impl GitFolders {
    fn root_of(&mut self, path: &Path) -> Option<PathBuf> {
        let parent = path.parent()?;
        let root = self.roots.entry(parent.to_owned());
        let root = root.or_insert_with(|| worktree_of(parent).map(|worktree| worktree.root));
        root.clone()
    }

    /// `dir` の中に、管理しているファイルがあるか。確かめられなければ `None`
    fn tracks(&mut self, dir: &Path) -> Option<bool> {
        let Some(root) = self.root_of(dir) else {
            return Some(false);
        };
        let folders = self.folders.entry(root);
        let folders = folders.or_insert_with_key(|root| tracked_folders(root).ok());
        Some(folders.as_ref()?.contains(&file_id(dir).ok()?))
    }

    /// Git が無視するか。リポジトリの外なら `None`
    fn ignores(&mut self, dir: &Path) -> Option<bool> {
        let mut git = git(&self.root_of(dir)?);
        let status = git.args(["check-ignore", "-q", "--"]).arg(dir).status();
        Some(status.is_ok_and(|status| status.success()))
    }
}

/// リポジトリに設定されたプログラムを動かさず、index も書き換えない `git`。
///
/// 中身の一部だけを取り寄せたリポジトリでは、足りないものを取りに行くときに、設定されたコマンドを動かす。
fn git(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"])
        .arg(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        // `GIT_NO_LAZY_FETCH` を知らない版のために、通信の方法も1つも認めない。
        .env("GIT_ALLOW_PROTOCOL", "")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    git
}

#[cfg(unix)]
fn file_id(path: &Path) -> io::Result<FileId> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(unix)]
fn tracked_folders(root: &Path) -> io::Result<HashSet<FileId>> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let output = git(root).args(["ls-files", "-z"]).output()?;
    if !output.status.success() {
        return Err(io::Error::other("git ls-files に失敗しました"));
    }
    let mut names = HashSet::new();
    for file in output.stdout.split(|byte| *byte == 0) {
        // 途中のフォルダを知っていれば、その上も知っている。
        for folder in Path::new(OsStr::from_bytes(file)).ancestors().skip(1) {
            if folder.as_os_str().is_empty() || !names.insert(folder) {
                break;
            }
        }
    }
    // 管理しているが、手元では消してあるものもある。
    let folders = names.into_iter().map(|name| file_id(&root.join(name)));
    Ok(folders.filter_map(Result::ok).collect())
}

#[cfg(not(unix))]
fn file_id(_: &Path) -> io::Result<FileId> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
fn tracked_folders(_: &Path) -> io::Result<HashSet<FileId>> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(all(test, unix))]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::HarnessHomes;

    fn run(dir: &Path, args: &[&str]) {
        let status = git(dir).args(args).status().unwrap();
        assert!(status.success(), "{args:?}");
    }

    /// `dir` に、一覧に出る大きさのファイルを置く。
    fn fill(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("data"), vec![1; 1_200_000]).unwrap();
    }

    /// 今日ずっと `work` でコマンドが動いていたことにして、見つかるものを返す。
    fn folders_in(home: &Path) -> Vec<MadeFolder> {
        let homes = HarnessHomes {
            claude: home.join(".claude"),
            codex: home.join(".codex"),
            t3: home.join(".t3"),
            cmux: home.join(".cmuxterm"),
            gemini: home.join(".gemini"),
            grok: home.join(".grok"),
            others: Vec::new(),
        };
        let now = to_millis(Ok(std::time::SystemTime::now())).unwrap();
        let time = |at| jiff::Timestamp::from_millisecond(at).unwrap().to_string();
        let lines = [
            json!({"type": "assistant", "timestamp": time(now - 1_800_000), "cwd": home.join("work"),
                   "message": {"content": [{"type": "tool_use", "id": "a", "name": "Bash",
                                            "input": {"command": "make"}}]}}),
            json!({"type": "user", "timestamp": time(now + 60_000),
                   "message": {"content": [{"type": "tool_result", "tool_use_id": "a"}]}}),
        ];
        let log = homes.claude.join("projects/work/s.jsonl");
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(log, format!("{}\n{}\n", lines[0], lines[1])).unwrap();

        let mut store = CommandStore::default();
        store.refresh(&homes, home, &[Harness::ClaudeCode], |_| {});
        let mut found = store.folders(&[home.join("work/skipped")]);
        found.sort_by(|a, b| a.path.cmp(&b.path));
        found
    }

    #[test]
    fn only_folders_that_a_tool_makes_again_are_movable() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let work = home.join("work");
        let app = work.join("app");
        fs::create_dir_all(app.join("src")).unwrap();
        run(&app, &["init", "-q"]);
        let write = |name: &str, text: &str| fs::write(app.join(name), text).unwrap();
        write(".gitignore", "node_modules\nbuild\n/data\n");
        write("package.json", "{}");
        write("src/index.js", "");
        run(&app, &["add", "."]);
        for name in ["node_modules/a/b", "build", "dist", "data", "src/assets"] {
            fill(&app.join(name));
        }
        // 作業フォルダの直下で、Git の外にあるもの。
        fill(&work.join("notes"));
        fill(&work.join("target"));
        fill(&work.join("skipped/node_modules"));
        fs::create_dir_all(work.join("tiny")).unwrap();
        fs::create_dir_all(work.join("game/build")).unwrap();
        fill(&work.join("game/build"));
        fs::write(work.join("game/project.godot"), "").unwrap();
        fs::write(work.join("game/package.json"), "").unwrap();
        run(
            &app,
            &[
                "-c",
                "user.name=a",
                "-c",
                "user.email=a@example.com",
                "commit",
                "-qm",
                "a",
            ],
        );
        run(&app, &["worktree", "add", "-q", "../tree"]);
        fill(&work.join("tree/out"));

        let found = folders_in(&home);
        let names: Vec<_> = found
            .iter()
            .map(|one| {
                (
                    one.path.strip_prefix(&work).unwrap().to_str().unwrap(),
                    one.lock,
                )
            })
            .collect();
        let locked = Some(DiskLock::NotRebuildable);
        assert_eq!(
            names,
            [
                ("app/build", None),
                ("app/data", locked),
                // Git が無視していないものは、これから登録する成果物かもしれない。
                ("app/dist", locked),
                ("app/node_modules", None),
                ("app/src/assets", locked),
                // 書き出したゲームのほかに、動画などを置くことがある。
                ("game", locked),
                ("notes", locked),
                // 隣に Cargo.toml などがない。
                ("target", locked),
                ("tree", Some(DiskLock::Worktree)),
            ]
        );
        assert_eq!(found[3].project, app);
        assert!(found[3].size.allocated >= 1_200_000);
        assert!(found[3].is_movable());
        assert!(!found[1].is_movable());

        // 作り直されたフォルダは、調べたときのものではない。
        fs::remove_dir_all(app.join("build")).unwrap();
        assert!(!found[0].is_movable());
        std::thread::sleep(std::time::Duration::from_millis(5));
        fill(&app.join("build"));
        assert!(!found[0].is_movable());
        // 後から Git に登録されたものも移さない。
        run(&app, &["add", "-f", "node_modules/a/b/data"]);
        assert!(!found[3].is_movable());
    }

    /// Git で管理していない場所では、道具だけが付ける名前のものに限る。
    #[test]
    fn common_names_are_locked_outside_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().canonicalize().unwrap();
        fs::write(project.join("package.json"), "{}").unwrap();
        let lock = |name: &str| {
            fs::create_dir_all(project.join(name)).unwrap();
            lock_of(&project.join(name), &mut GitFolders::default())
        };
        assert_eq!(lock("node_modules"), (project.clone(), None));
        let locked = Some(DiskLock::NotRebuildable);
        assert_eq!(lock("out"), (project.clone(), locked));
    }

    /// 知らない場所のリポジトリも調べるので、その設定に書かれたコマンドは動かさない。
    #[test]
    fn commands_configured_in_a_repository_never_run() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (app, script, trace) = (root.join("app"), root.join("run.sh"), root.join("ran"));
        fs::write(&script, format!("#!/bin/sh\ntouch '{}'\n", trace.display())).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::create_dir_all(app.join("web/node_modules")).unwrap();
        fs::write(app.join("web/package.json"), "{}").unwrap();
        run(&app, &["init", "-q"]);
        fs::write(app.join("web/.gitignore"), "node_modules\n").unwrap();
        run(&app, &["add", "web/.gitignore"]);

        // `.gitignore` の中身を持たず、読むには取り寄せる必要がある状態にする。
        run(&app, &["update-index", "--skip-worktree", "web/.gitignore"]);
        fs::remove_file(app.join("web/.gitignore")).unwrap();
        fs::remove_dir_all(app.join(".git/objects")).unwrap();
        fs::create_dir_all(app.join(".git/objects")).unwrap();
        for (key, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("remote.origin.promisor", "true"),
            ("remote.origin.url", "ssh://localhost/app"),
            ("core.sshCommand", script.to_str().unwrap()),
            ("core.fsmonitor", script.to_str().unwrap()),
        ] {
            run(&app, &["config", key, value]);
        }

        let (_, lock) = lock_of(&app.join("web/node_modules"), &mut GitFolders::default());
        assert_eq!(lock, Some(DiskLock::NotRebuildable));
        assert!(!trace.exists());
    }

    #[test]
    fn hard_links_are_counted_once() {
        let dir = tempfile::tempdir().unwrap();
        fill(dir.path());
        let alone = usage_of(dir.path()).allocated;
        fs::hard_link(dir.path().join("data"), dir.path().join("same")).unwrap();
        assert_eq!(usage_of(dir.path()).allocated, alone);
    }
}
