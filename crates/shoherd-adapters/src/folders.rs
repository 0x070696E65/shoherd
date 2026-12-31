//! エージェントが作ったフォルダを探し、ゴミ箱に移すと何を失うかを見分ける。
//!
//! 作ったフォルダの名前は、ログに残らない。コマンドを動かしていた間に、その場所にできたフォルダを、
//! エージェントが作ったとみなす。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use rayon::prelude::*;
use shoherd_core::{DiskSource, FolderKind, Millis};

use crate::commands::{CommandStore, Timeline};
use crate::discover::to_millis;
use crate::disk::{Size, usage_of};
use crate::git::{is_linked_worktree, worktree_of};
use crate::tally::{Tally, crew};

/// 片付ける意味のない、小さなものは出さない。
const SMALLEST: u64 = 1_000_000;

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
    pub source: DiskSource,
    /// リンクを解決した場所
    pub path: PathBuf,
    /// 作った会話の作業名
    pub title: Option<String>,
    pub size: Size,
    born_at: Millis,
    /// 作り直す元があるフォルダ。ここでプロセスが動いていれば、使っているかもしれない
    pub project: PathBuf,
    pub kind: FolderKind,
}

impl MadeFolder {
    /// T3 Code が作った作業ツリー。大きさは、まだ測っていない。
    pub fn t3_worktree(path: &Path, title: Option<String>) -> Option<Self> {
        let path = path.canonicalize().ok()?;
        let (project, kind) = classify(&path, &GitFolders::default())?;
        Some(Self {
            source: DiskSource::T3Code,
            title,
            size: Size::default(),
            born_at: born_at(&path)?,
            project,
            kind,
            path,
        })
    }

    /// 調べたときと同じフォルダで、失うものも変わっていないか。
    pub fn is_same(&self) -> bool {
        self.path.canonicalize().is_ok_and(|real| real == self.path)
            && born_at(&self.path) == Some(self.born_at)
            && classify(&self.path, &GitFolders::default())
                .is_some_and(|(_, kind)| kind == self.kind)
    }

    /// まとめて大きさを測る。
    pub fn measure(folders: &mut [Self], tally: &Tally) {
        // 作り直せるものは大きいことが多い。残り1件で待たせないよう、先に全員で測る。
        let is_large = |folder: &Self| folder.kind == FolderKind::Rebuildable;
        folders.sort_by_key(|folder| !is_large(folder));
        crew().install(|| {
            for group in folders.chunk_by_mut(|a, b| is_large(a) == is_large(b)) {
                group.par_iter_mut().for_each(|folder| {
                    folder.size = usage_of(&folder.path);
                    tally.finish();
                });
            }
        });
    }
}

impl CommandStore {
    /// エージェントが作ったフォルダ。`skip` の中は調べない。
    pub fn folders(&self, skip: &[PathBuf], tally: &Tally) -> Vec<MadeFolder> {
        let skip = skip.iter().filter_map(|dir| dir.canonicalize().ok());
        let skip: Vec<_> = skip.collect();
        let mut roots: Vec<&Path> = self.places().collect::<HashSet<_>>().into_iter().collect();
        // 外側から順に並ぶので、すでに選んだ場所の中を除ける。
        roots.sort_unstable();
        roots.dedup_by(|root, last| root.starts_with(last));

        let search = Search {
            timeline: &self.timeline(),
            skip: &skip,
            git: GitFolders::default(),
            tally,
        };
        let look = |root: &&Path| search.look(root);
        let mut found: Vec<_> = crew().install(|| roots.par_iter().flat_map_iter(look).collect());
        MadeFolder::measure(&mut found, tally);
        found.retain(|folder| folder.size.allocated >= SMALLEST);
        found
    }
}

struct Search<'a> {
    timeline: &'a Timeline<'a>,
    skip: &'a [PathBuf],
    git: GitFolders,
    tally: &'a Tally<'a>,
}

impl Search<'_> {
    fn look(&self, dir: &Path) -> Vec<MadeFolder> {
        if self.skip.iter().any(|skip| skip == dir) {
            return Vec::new();
        }
        let maker = born_at(dir).and_then(|born| Some((born, self.timeline.maker(dir, born)?)));
        let Some((born_at, maker)) = maker else {
            if PACKAGES.iter().any(|name| dir.ends_with(name)) {
                return Vec::new();
            }
            return self.look_inside(dir);
        };
        // 調べない場所を含むフォルダは、まとめて移せない。
        let holds_skipped = self.skip.iter().any(|skip| skip.starts_with(dir));
        let kind = (!holds_skipped).then(|| classify(dir, &self.git)).flatten();
        let Some((project, kind)) = kind else {
            return self.look_inside(dir);
        };
        self.tally.expect(1);
        vec![MadeFolder {
            source: maker.harness.into(),
            path: dir.to_owned(),
            title: maker.title.map(str::to_owned),
            size: Size::default(),
            born_at,
            project,
            kind,
        }]
    }

    fn look_inside(&self, dir: &Path) -> Vec<MadeFolder> {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        let folders = entries
            // リンクは `is_dir` にならないので、たどらない。
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| entry.file_name() != ".git");
        let folders: Vec<_> = folders.map(|entry| entry.path()).collect();
        let found = folders.par_iter().flat_map_iter(|folder| self.look(folder));
        found.collect()
    }
}

/// 作られた時刻。取れない環境では、エージェントが作ったか分からない。
fn born_at(path: &Path) -> Option<Millis> {
    let metadata = fs::symlink_metadata(path).ok()?;
    metadata.is_dir().then_some(())?;
    to_millis(metadata.created()).ok()
}

/// どの深さでも、中にリポジトリがあるか。道具が作り直すフォルダの中は、部品なので見ない。
fn holds_repository(dir: &Path) -> bool {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    folders.any(|entry| {
        let path = entry.path();
        path.join(".git").exists()
            || !matches!(rebuilt_from(&path), Some((_, false))) && holds_repository(&path)
    })
}

/// 使っているプロセスを探す場所と種類。1つのフォルダとして移せない成果物なら `None`
fn classify(dir: &Path, git: &GitFolders) -> Option<(PathBuf, FolderKind)> {
    if dir.join(".git").exists() {
        return is_linked_worktree(dir).then(|| (dir.to_owned(), FolderKind::Worktree));
    }
    // Git で管理しているファイルが入っていれば、成果物とみなす。
    if git.tracks(dir) == Some(true) {
        return None;
    }
    let (project, kind) = kind_of(dir, git);
    (kind == FolderKind::Rebuildable || !holds_repository(dir)).then_some((project, kind))
}

fn kind_of(path: &Path, git: &GitFolders) -> (PathBuf, FolderKind) {
    let Some((project, is_common_name)) = rebuilt_from(path) else {
        return (path.to_owned(), FolderKind::Unknown);
    };
    // Git が無視していないものは、まだ登録していない成果物かもしれない。
    let is_rebuildable =
        git.tracks(path) == Some(false) && git.ignores(path).unwrap_or(!is_common_name);
    let kind = if is_rebuildable {
        FolderKind::Rebuildable
    } else {
        FolderKind::Unknown
    };
    (project.to_owned(), kind)
}

/// コマンドが作り直すフォルダの名前か。
pub(crate) fn is_rebuilt(dir: &Path) -> bool {
    PACKAGES.iter().any(|name| dir.ends_with(name)) || rebuilt_from(dir).is_some()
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
pub(crate) struct GitFolders {
    /// 今でなく、この時刻に管理していたものを調べる。ファイルも見分ける
    before: Option<Millis>,
    roots: Mutex<HashMap<PathBuf, Option<PathBuf>>>,
    repositories: Mutex<HashMap<PathBuf, Arc<Repository>>>,
}

/// 1つのリポジトリについて、調べたこと。同じことを、いくつものスレッドが別々に調べないようにする。
#[derive(Default)]
struct Repository {
    tracked: OnceLock<Option<HashSet<FileId>>>,
    ignored: OnceLock<HashSet<FileId>>,
}

impl GitFolders {
    pub fn before(at: Millis) -> Self {
        Self {
            before: Some(at),
            ..Self::default()
        }
    }

    fn root_of(&self, path: &Path) -> Option<PathBuf> {
        let parent = path.parent()?;
        let roots = || self.roots.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(root) = roots().get(parent) {
            return root.clone();
        }
        let root = worktree_of(parent).map(|worktree| worktree.root);
        roots().insert(parent.to_owned(), root.clone());
        root
    }

    /// `dir` の中に、管理しているファイルがあるか。確かめられなければ `None`
    pub fn tracks(&self, dir: &Path) -> Option<bool> {
        let Some(root) = self.root_of(dir) else {
            return Some(false);
        };
        let repository = self.repository(&root);
        let tracked = || tracked_folders(&root, self.before).ok();
        let folders = repository.tracked.get_or_init(tracked).as_ref()?;
        Some(folders.contains(&file_id(dir).ok()?))
    }

    fn repository(&self, root: &Path) -> Arc<Repository> {
        let known = self.repositories.lock();
        let mut known = known.unwrap_or_else(PoisonError::into_inner);
        Arc::clone(known.entry(root.to_owned()).or_default())
    }

    /// Git が無視するフォルダか。リポジトリの全体をまとめて調べるので、いくつも確かめるときに使う
    pub fn skips(&self, dir: &Path) -> bool {
        let Some(root) = self.root_of(dir) else {
            return false;
        };
        let repository = self.repository(&root);
        let ignored = || ignored_folders(&root).unwrap_or_default();
        let ignored = repository.ignored.get_or_init(ignored);
        file_id(dir).is_ok_and(|id| ignored.contains(&id))
    }

    /// Git が無視するか。リポジトリの外なら `None`
    fn ignores(&self, dir: &Path) -> Option<bool> {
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
#[cfg(unix)]
fn output_of(root: &Path, args: &[&str]) -> io::Result<Vec<u8>> {
    let output = git(root).args(args).output()?;
    let is_done = output.status.success();
    is_done
        .then_some(output.stdout)
        .ok_or_else(|| io::Error::other("git failed"))
}

/// Git が、フォルダごと無視しているもの。
#[cfg(unix)]
fn ignored_folders(root: &Path) -> io::Result<HashSet<FileId>> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    #[rustfmt::skip]
    let args = ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"];
    let names = output_of(root, &args)?;
    let folders = names
        .split(|byte| *byte == 0)
        .filter_map(|name| name.strip_suffix(b"/"));
    let folders = folders.map(|name| file_id(&root.join(OsStr::from_bytes(name))));
    Ok(folders.filter_map(Result::ok).collect())
}

#[cfg(unix)]
fn tracked_folders(root: &Path, before: Option<Millis>) -> io::Result<HashSet<FileId>> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let run = |args: &[&str]| output_of(root, args);
    let files = match before {
        None => run(&["ls-files", "-z"])?,
        Some(at) => {
            let at = jiff::Timestamp::from_millisecond(at).map_err(io::Error::other)?;
            let commit = run(&["rev-list", "-1", &format!("--before={at:.0}"), "HEAD"])?;
            let commit = String::from_utf8_lossy(&commit);
            if commit.trim().is_empty() {
                return Ok(HashSet::new());
            }
            run(&["ls-tree", "-r", "-z", "--name-only", commit.trim()])?
        }
    };
    let mut names = HashSet::new();
    for file in files.split(|byte| *byte == 0) {
        if before.is_some() && !file.is_empty() {
            names.insert(Path::new(OsStr::from_bytes(file)));
        }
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
fn ignored_folders(_: &Path) -> io::Result<HashSet<FileId>> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
fn tracked_folders(_: &Path, _: Option<Millis>) -> io::Result<HashSet<FileId>> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(all(test, unix))]
mod tests {
    use serde_json::json;
    use shoherd_core::Harness;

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
            t3: vec![home.join(".t3")],
            orca: Vec::new(),
            cmux: home.join(".cmuxterm"),
            gemini: home.join(".gemini"),
            grok: home.join(".grok"),
            opencode: home.join(".local/share/opencode"),
            opencode_config: home.join(".config/opencode"),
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
        let told = Mutex::new(Vec::new());
        let tell = |progress| told.lock().unwrap().push(progress);
        let tally = Tally::new(&tell);
        store.refresh(&homes, home, &[Harness::ClaudeCode], &tally);
        let mut found = store.folders(&[home.join("work/holder/skipped")], &tally);
        found.sort_by(|a, b| a.path.cmp(&b.path));

        // ログだけでなく、測ったフォルダも、出さなかった小さなものまで数える。
        let told = told.into_inner().unwrap();
        assert!(told.is_sorted_by_key(|progress| (progress.done, progress.total)));
        let last = told.last().unwrap();
        assert!(last.done == last.total && last.total > found.len() + 1);
        found
    }

    #[test]
    fn what_is_lost_by_moving_a_folder_is_told_apart() {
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
        fill(&work.join("holder/skipped/node_modules"));
        fs::create_dir_all(work.join("tiny")).unwrap();
        // 奥にリポジトリがあるものは、まとめて1つにはしない。部品として取り寄せたものは数えない。
        fill(&work.join("clones/a/b/c/d/repo/.git"));
        fill(&work.join("clones/logs"));
        fill(&work.join("trial/node_modules/a/.git"));
        fs::write(work.join("trial/package.json"), "{}").unwrap();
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
                    one.kind,
                )
            })
            .collect();
        let (rebuildable, unknown) = (FolderKind::Rebuildable, FolderKind::Unknown);
        assert_eq!(
            names,
            [
                ("app/build", rebuildable),
                ("app/data", unknown),
                // Git が無視していないものは、これから登録する成果物かもしれない。
                ("app/dist", unknown),
                ("app/node_modules", rebuildable),
                ("app/src/assets", unknown),
                ("clones/logs", unknown),
                // 書き出したゲームのほかに、動画などを置くことがある。
                ("game", unknown),
                ("notes", unknown),
                // 隣に Cargo.toml などがない。
                ("target", unknown),
                ("tree", FolderKind::Worktree),
                ("trial", unknown),
            ]
        );
        assert_eq!(found[3].project, app);
        assert!(found[3].size.allocated >= 1_200_000);
        assert!(found.iter().all(MadeFolder::is_same));

        // 作り直されたフォルダは、調べたときのものではない。
        fs::remove_dir_all(app.join("build")).unwrap();
        assert!(!found[0].is_same());
        std::thread::sleep(std::time::Duration::from_millis(5));
        fill(&app.join("build"));
        assert!(!found[0].is_same());
        // 後から Git に登録されたもの、中にリポジトリができたもの、作り直せなくなったものも移さない。
        run(&app, &["add", "-f", "data"]);
        run(&work.join("notes"), &["init", "-q"]);
        fs::remove_file(app.join("package.json")).unwrap();
        for index in [1, 7, 3] {
            assert!(!found[index].is_same(), "{index}");
        }
    }

    /// Git で管理していない場所では、道具だけが付ける名前のものに限る。
    #[test]
    fn common_names_are_not_trusted_outside_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().canonicalize().unwrap();
        fs::write(project.join("package.json"), "{}").unwrap();
        let kind = |name: &str| {
            fs::create_dir_all(project.join(name)).unwrap();
            kind_of(&project.join(name), &GitFolders::default())
        };
        let rebuildable = FolderKind::Rebuildable;
        assert_eq!(kind("node_modules"), (project.clone(), rebuildable));
        assert_eq!(kind("out"), (project.clone(), FolderKind::Unknown));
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

        let (_, kind) = kind_of(&app.join("web/node_modules"), &GitFolders::default());
        assert_eq!(kind, FolderKind::Unknown);
        assert!(!trace.exists());
    }

    #[test]
    fn hard_links_are_counted_once() {
        let dir = tempfile::tempdir().unwrap();
        fill(dir.path());
        let measure = || usage_of(dir.path()).allocated;
        let alone = measure();
        fs::hard_link(dir.path().join("data"), dir.path().join("same")).unwrap();
        assert_eq!(measure(), alone);
    }
}
