//! 会話ログに残る、エージェントが作成したファイルの記録。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::SystemTime;

use capataz_core::{DiskLock, Harness, Millis, Progress};
use memchr::memmem;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::HarnessHomes;
use crate::discover::{entries, to_millis};
use crate::disk::open_log;
use crate::git::worktree_of;
use crate::lines::{each_line, read_lines};
use crate::log::parse_time;

/// 作成日時と記録の時刻がこれ以上違えば、別のファイルに置き換わっている。
const SAME_FILE: Millis = 60_000;
const WORKERS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    path: PathBuf,
    at: Millis,
    created: bool,
}

#[derive(Debug, Clone, Default)]
struct Scanned {
    len: u64,
    modified: Option<SystemTime>,
    next: u64,
    session_id: String,
    title: Option<String>,
    records: Vec<Record>,
}

/// 作成の記録があり、今も残っているファイル。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub harness: Harness,
    pub path: PathBuf,
    pub session_id: String,
    pub title: Option<String>,
    pub bytes: u64,
    pub modified_at: Millis,
    /// 最後の記録より後に内容が変わっている
    pub changed: bool,
    pub lock: Option<DiskLock>,
}

/// 全ログから集めた記録。2回目からは、変わったログだけを読む。
#[derive(Debug, Default)]
pub struct RecordStore {
    logs: HashMap<PathBuf, (Harness, Scanned)>,
}

impl RecordStore {
    pub fn refresh(
        &mut self,
        homes: &HarnessHomes,
        harnesses: &[Harness],
        progress: impl Fn(Progress) + Sync,
    ) {
        let mut logs = Vec::new();
        for harness in harnesses {
            match harness {
                Harness::ClaudeCode => {
                    find_logs(&homes.claude.join("projects"), *harness, &mut logs)
                }
                Harness::Codex => {
                    find_logs(&homes.codex.join("sessions"), *harness, &mut logs);
                    find_logs(&homes.codex.join("archived_sessions"), *harness, &mut logs);
                }
                // 作ったファイルは、まだ集めない。
                Harness::Agy | Harness::Grok => {}
            }
        }

        let mut old = std::mem::take(&mut self.logs);
        let jobs: Vec<_> = logs
            .into_iter()
            .map(|(harness, path)| {
                let known = old.remove(&path).map(|(_, scanned)| scanned);
                Mutex::new((harness, path, known.unwrap_or_default()))
            })
            .collect();
        let total = jobs.len();
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        thread::scope(|scope| {
            for _ in 0..WORKERS {
                scope.spawn(|| {
                    while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let mut job = job.lock().expect("1つの仕事は1つのスレッドだけが扱う");
                        let (harness, path, scanned) = &mut *job;
                        // 読めないログが1つあっても、残りを続ける。
                        let _ = scan(*harness, path, scanned);
                        let done = done.fetch_add(1, Ordering::Relaxed) + 1;
                        progress(Progress { done, total });
                    }
                });
            }
        });
        self.logs = jobs
            .into_iter()
            .filter_map(|job| job.into_inner().ok())
            .map(|(harness, path, scanned)| (path, (harness, scanned)))
            .collect();
    }

    /// 今も残っているファイル。`skip` の中にあるものは除く。
    pub fn created(&self, skip: &[PathBuf]) -> Vec<Created> {
        let mut times: HashMap<&Path, Vec<Millis>> = HashMap::new();
        let mut owners: HashMap<&Path, (Millis, Harness, &Scanned)> = HashMap::new();
        for (harness, scanned) in self.logs.values() {
            for record in &scanned.records {
                times.entry(&record.path).or_default().push(record.at);
                if record.created {
                    let owner = owners
                        .entry(&record.path)
                        .or_insert((record.at, *harness, scanned));
                    if record.at > owner.0 {
                        *owner = (record.at, *harness, scanned);
                    }
                }
            }
        }

        let skip: Vec<_> = skip
            .iter()
            .filter_map(|dir| dir.canonicalize().ok())
            .collect();
        let mut tracked = TrackedFiles::default();
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        for (path, (_, harness, scanned)) in owners {
            let Some(real) = real_file(path) else {
                continue;
            };
            if skip.iter().any(|dir| real.starts_with(dir)) || !seen.insert(real.clone()) {
                continue;
            }
            let Ok(metadata) = fs::symlink_metadata(&real) else {
                continue;
            };
            let times = &times[path];
            let modified_at = to_millis(metadata.modified()).unwrap_or_default();
            let last = times.iter().copied().max().unwrap_or_default();
            found.push(Created {
                harness,
                lock: match tracked.contains(&real) {
                    Some(true) => Some(DiskLock::Tracked),
                    None => Some(DiskLock::Unverified),
                    Some(false) => identity_lock(to_millis(metadata.created()).ok(), times),
                },
                path: real,
                session_id: scanned.session_id.clone(),
                title: scanned.title.clone(),
                bytes: metadata.len(),
                modified_at,
                changed: modified_at > last + SAME_FILE,
            });
        }
        found
    }

    /// 1つのファイルだけを、今の状態で調べ直す。
    pub fn recheck(&self, created: &Created) -> Option<Created> {
        let now = real_file(&created.path)?;
        let metadata = fs::symlink_metadata(&now).ok()?;
        let times: Vec<_> = self
            .logs
            .values()
            .flat_map(|(_, scanned)| &scanned.records)
            // 名前が違うものは、リンクを解決するまでもなく別のファイル。
            .filter(|record| record.path.file_name() == now.file_name())
            .filter(|record| real_file(&record.path).as_ref() == Some(&now))
            .map(|record| record.at)
            .collect();
        Some(Created {
            lock: match TrackedFiles::default().contains(&now) {
                Some(true) => Some(DiskLock::Tracked),
                None => Some(DiskLock::Unverified),
                Some(false) => identity_lock(to_millis(metadata.created()).ok(), &times),
            },
            bytes: metadata.len(),
            ..created.clone()
        })
    }
}

fn identity_lock(born_at: Option<Millis>, times: &[Millis]) -> Option<DiskLock> {
    let Some(born_at) = born_at else {
        return Some(DiskLock::Unverified);
    };
    let is_same = times.iter().any(|at| (at - born_at).abs() <= SAME_FILE);
    (!is_same).then_some(DiskLock::Replaced)
}

/// 親フォルダのリンクを解決した、通常のファイルの場所。ファイル自体がリンクなら `None`
fn real_file(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?))
}

/// ファイルの実体（デバイスと inode）。
///
/// macOS では、大文字と小文字や濁点の表し方が違う名前でも同じファイルを指すため、名前では比べない。
type FileId = (u64, u64);

/// 作業ツリーごとの、Git が管理しているファイル。
#[derive(Default)]
struct TrackedFiles {
    roots: HashMap<PathBuf, Option<PathBuf>>,
    files: HashMap<PathBuf, Option<HashSet<FileId>>>,
}

impl TrackedFiles {
    /// 確かめられなければ `None`
    fn contains(&mut self, path: &Path) -> Option<bool> {
        let parent = path.parent()?;
        let root = self
            .roots
            .entry(parent.to_owned())
            .or_insert_with(|| worktree_of(parent).map(|worktree| worktree.root));
        let Some(root) = root else {
            return Some(false);
        };
        let files = self
            .files
            .entry(root.clone())
            .or_insert_with(|| tracked_files(root).ok());
        Some(files.as_ref()?.contains(&file_id(path).ok()?))
    }
}

#[cfg(unix)]
fn file_id(path: &Path) -> io::Result<FileId> {
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(unix)]
fn tracked_files(root: &Path) -> io::Result<HashSet<FileId>> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    // 設定された補助プログラムを動かさず、index も書き換えない。
    let output = Command::new("git")
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false", "-C"])
        .arg(root)
        .args(["ls-files", "-z"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("git ls-files に失敗しました"));
    }
    let names = output.stdout.split(|byte| *byte == 0);
    Ok(names
        .filter(|name| !name.is_empty())
        // 管理しているが、手元では消してあるものもある。
        .filter_map(|name| file_id(&root.join(OsStr::from_bytes(name))).ok())
        .collect())
}

#[cfg(not(unix))]
fn file_id(_: &Path) -> io::Result<FileId> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(unix))]
fn tracked_files(_: &Path) -> io::Result<HashSet<FileId>> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// `dir` の中の会話ログ。サブエージェントのログも含める。
fn find_logs(dir: &Path, harness: Harness, logs: &mut Vec<(Harness, PathBuf)>) {
    for (path, _) in entries(dir, false) {
        let name = path.to_string_lossy();
        if name.ends_with(".jsonl") || (harness == Harness::Codex && name.ends_with(".jsonl.zst")) {
            logs.push((harness, path));
        }
    }
    for (folder, _) in entries(dir, true) {
        find_logs(&folder, harness, logs);
    }
}

fn scan(harness: Harness, path: &Path, scanned: &mut Scanned) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    let (len, modified) = (metadata.len(), metadata.modified().ok());
    if scanned.modified.is_some() && (scanned.len, scanned.modified) == (len, modified) {
        return Ok(());
    }
    let is_zst = path.extension().is_some_and(|kind| kind == "zst");
    if len < scanned.next || is_zst {
        *scanned = Scanned::default();
    }
    if scanned.session_id.is_empty() {
        scanned.session_id = session_id(harness, path);
    }

    let finders = Finders::new(harness);
    if is_zst {
        each_line(open_log(path)?, |line| finders.read(line, scanned))?;
    } else {
        let start = scanned.next;
        let file = fs::File::open(path)?;
        scanned.next = read_lines(file, start, len, |line| finders.read(line, scanned))?;
    }
    scanned.len = len;
    scanned.modified = modified;
    Ok(())
}

/// 作成したセッションの ID。サブエージェントのログでは、親のセッションにする。
fn session_id(harness: Harness, path: &Path) -> String {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.split('.').next().unwrap_or_default().to_owned()
    };
    match harness {
        Harness::ClaudeCode => path
            .ancestors()
            .find(|dir| dir.file_name().is_some_and(|name| name == "subagents"))
            .and_then(Path::parent)
            .map_or_else(|| name(path), name),
        Harness::Codex => {
            let name = name(path);
            let start = name.len().saturating_sub(36);
            name.get(start..).unwrap_or_default().to_owned()
        }
        Harness::Agy | Harness::Grok => name(path),
    }
}

/// 必要な行だけを JSON として読むため、先に文字列で絞り込む。
struct Finders {
    harness: Harness,
    change: memmem::Finder<'static>,
    path: memmem::Finder<'static>,
    title: memmem::Finder<'static>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeLine<'a> {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    #[serde(borrow)]
    tool_use_result: Option<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeChange {
    #[serde(rename = "type")]
    kind: Option<String>,
    file_path: Option<PathBuf>,
}

#[derive(Deserialize)]
struct CodexLine {
    timestamp: Option<String>,
    payload: CodexPayload,
}

#[derive(Deserialize)]
struct CodexPayload {
    item: Option<CodexItem>,
}

#[derive(Deserialize)]
struct CodexItem {
    #[serde(rename = "type")]
    kind: String,
    status: Option<String>,
    #[serde(default)]
    changes: HashMap<PathBuf, CodexChange>,
}

#[derive(Deserialize)]
struct CodexChange {
    #[serde(rename = "type")]
    kind: String,
}

impl Finders {
    fn new(harness: Harness) -> Self {
        let (change, path) = match harness {
            Harness::ClaudeCode => ("\"toolUseResult\"", "\"filePath\""),
            Harness::Codex => ("\"FileChange\"", "\"changes\""),
            Harness::Agy | Harness::Grok => ("\"write_to_file\"", "\"TargetFile\""),
        };
        Self {
            harness,
            change: memmem::Finder::new(change),
            path: memmem::Finder::new(path),
            title: memmem::Finder::new("-title\""),
        }
    }

    fn read(&self, line: &[u8], scanned: &mut Scanned) {
        let has_change = self.path.find(line).is_some() && self.change.find(line).is_some();
        match self.harness {
            Harness::ClaudeCode if has_change || self.title.find(line).is_some() => {
                read_claude(line, scanned);
            }
            Harness::Codex if has_change => read_codex(line, scanned),
            _ => {}
        }
    }
}

fn read_claude(line: &[u8], scanned: &mut Scanned) {
    let Ok(line) = serde_json::from_slice::<ClaudeLine>(line) else {
        return;
    };
    match line.kind.as_deref() {
        // 利用者が付けた題を、自動の題より優先する。
        Some("custom-title") => scanned.title = line.custom_title,
        Some("ai-title") if scanned.title.is_none() => scanned.title = line.ai_title,
        _ => {}
    }
    let change = line
        .tool_use_result
        .and_then(|raw| serde_json::from_str::<ClaudeChange>(raw.get()).ok());
    if let Some(ClaudeChange {
        kind,
        file_path: Some(path),
    }) = change
        && let Some(at) = line.timestamp.as_deref().and_then(parse_time)
    {
        let created = kind.as_deref() == Some("create");
        scanned.records.push(Record { path, at, created });
    }
}

fn read_codex(line: &[u8], scanned: &mut Scanned) {
    let Ok(line) = serde_json::from_slice::<CodexLine>(line) else {
        return;
    };
    let (Some(item), Some(at)) = (
        line.payload.item,
        line.timestamp.as_deref().and_then(parse_time),
    ) else {
        return;
    };
    if item.kind == "FileChange" && item.status.as_deref() == Some("completed") {
        let records = item.changes.into_iter().map(|(path, change)| Record {
            path,
            at,
            created: change.kind == "add",
        });
        scanned.records.extend(records);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::{ID, homes, write};
    use serde_json::json;

    const BOTH: [Harness; 2] = [Harness::ClaudeCode, Harness::Codex];

    fn claude(path: &Path, at: &str, kind: &str) -> String {
        json!({"type": "user", "timestamp": at, "toolUseResult": {"type": kind, "filePath": path}})
            .to_string()
            + "\n"
    }

    fn codex(path: &Path, at: &str, kind: &str) -> String {
        json!({"type": "event_msg", "timestamp": at, "payload": {"type": "item_completed",
            "item": {"type": "FileChange", "status": "completed", "changes": {path.to_str().unwrap(): {"type": kind}}}}})
        .to_string()
            + "\n"
    }

    fn now() -> String {
        jiff::Timestamp::now().to_string()
    }

    fn summary(store: &RecordStore, skip: &[PathBuf]) -> Vec<(String, Option<DiskLock>)> {
        let mut found: Vec<_> = store
            .created(skip)
            .into_iter()
            .map(|file| {
                let name = file.path.file_name().unwrap().to_string_lossy();
                (name.into_owned(), file.lock)
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    }

    #[test]
    fn created_files_are_found_in_every_kind_of_log() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let work = dir.path().join("work");
        for name in ["a", "b", "c", "edited", "old"] {
            write(&work.join(name), "x");
        }
        write(&homes.claude.join("projects/p/memory/m.md"), "x");
        #[cfg(unix)]
        std::os::unix::fs::symlink(work.join("a"), work.join("link")).unwrap();

        let session = homes.claude.join("projects/p/s1.jsonl");
        let lines = [
            json!({"type": "ai-title", "aiTitle": "題"}).to_string() + "\n",
            claude(&work.join("a"), &now(), "create"),
            claude(&work.join("gone"), &now(), "create"),
            claude(&work.join("link"), &now(), "create"),
            claude(&work.join("edited"), &now(), "update"),
            claude(&work.join("old"), "2026-01-01T00:00:00Z", "create"),
            claude(
                &homes.claude.join("projects/p/memory/m.md"),
                &now(),
                "create",
            ),
        ];
        write(&session, &lines.concat());
        write(
            &homes.claude.join("projects/p/s1/subagents/agent-x.jsonl"),
            &claude(&work.join("b"), &now(), "create"),
        );
        write(
            &homes
                .codex
                .join(format!("sessions/2026/12/01/rollout-2026-{ID}.jsonl.zst")),
            &codex(&work.join("c"), &now(), "add"),
        );

        let mut store = RecordStore::default();
        store.refresh(&homes, &BOTH, |_| {});
        let skip = [homes.claude.clone(), homes.codex.clone()];
        assert_eq!(
            summary(&store, &skip),
            [
                ("a".into(), None),
                ("b".into(), None),
                ("c".into(), None),
                ("old".into(), Some(DiskLock::Replaced)),
            ]
        );
        let files = store.created(&skip);
        let of = |name: &str| files.iter().find(|file| file.path.ends_with(name)).unwrap();
        assert_eq!(of("a").title.as_deref(), Some("題"));
        assert_eq!(of("b").session_id, "s1");
        assert_eq!(of("c").session_id, ID);
        assert!(!of("a").changed);

        // 増えた分だけを読み足す。同じ記録を2回数えない。
        write(&work.join("d"), "x");
        let more = lines.concat() + &claude(&work.join("d"), &now(), "create");
        fs::write(&session, more).unwrap();
        store.refresh(&homes, &BOTH, |_| {});
        assert_eq!(summary(&store, &skip).len(), 5);
        assert_eq!(store.logs[&session].1.records.len(), 7);

        store.refresh(&homes, &[Harness::Codex], |_| {});
        assert_eq!(summary(&store, &skip).len(), 1);
    }

    #[test]
    fn files_managed_by_git_are_locked() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let repo = dir.path().join("repo");
        write(&repo.join("tracked"), "x");
        write(&repo.join("loose"), "x");
        write(&dir.path().join("broken/.git/HEAD"), "");
        write(&dir.path().join("broken/file"), "x");
        for args in [&["init", "-q"][..], &["add", "tracked"][..]] {
            let status = Command::new("git").arg("-C").arg(&repo).args(args).status();
            assert!(status.unwrap().success());
        }
        let created = ["repo/tracked", "repo/loose", "broken/file"]
            .map(|path| claude(&dir.path().join(path), &now(), "create"));
        write(&homes.claude.join("projects/p/s.jsonl"), &created.concat());

        let mut store = RecordStore::default();
        store.refresh(&homes, &BOTH, |_| {});
        assert_eq!(
            summary(&store, &[]),
            [
                ("file".into(), Some(DiskLock::Unverified)),
                ("loose".into(), None),
                ("tracked".into(), Some(DiskLock::Tracked)),
            ]
        );
        let loose = store
            .created(&[])
            .into_iter()
            .find(|file| file.lock.is_none());
        let loose = loose.unwrap();
        assert_eq!(store.recheck(&loose).unwrap().lock, None);
        fs::rename(&loose.path, repo.join("moved")).unwrap();
        assert_eq!(store.recheck(&loose), None);
    }
}
