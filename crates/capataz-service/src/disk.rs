//! 容量の計測と、ゴミ箱への移動。移動の仕様は specs/Trash.tla

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use capataz_adapters::{
    Conversation, ConversationGroup, Created, DiskScanner, HarnessHomes, Memory, RecordStore,
    Stamps, free_space, size_of, stamps_of,
};
use capataz_core::{
    CleanupPlan, CleanupResult, DiskEntry, DiskKind, DiskLock, DiskPart, DiskReport, DiskSource,
    DiskView, Harness, InUse, Millis, ProcessState, Progress, Status, display_line, mask,
};

use crate::monitor::Running;
use crate::processes::{is_codex, recorded_process};
use crate::service::{Error, Service, lock};

/// 画面に渡す内訳の件数。
const MAX_PARTS: usize = 50;
/// これより後に更新された会話は、使っている途中かもしれない。
const RECENT: Millis = 10 * 60_000;
/// 実行中の記録を読めないときに、使用中かもしれないとみなす期間。
const UNSURE: Millis = 24 * 60 * 60_000;
/// 使用中かを調べた結果を使い回してよい時間。
const FRESH: Duration = Duration::from_millis(500);

/// 1行分の、ゴミ箱に移せるもの。
#[derive(Clone)]
enum Target {
    Conversations(Vec<Conversation>),
    Folder(PathBuf),
    File(Created),
}

/// まとめて移す1件。会話なら、ログと同じ名前のフォルダ。
struct Unit {
    conversation: Option<Conversation>,
    created: Option<Created>,
    paths: Vec<PathBuf>,
    stamps: Stamps,
}

struct Plan {
    id: u64,
    view: DiskView,
    entry_id: String,
    /// 対象がこの中にあることを、移す直前にも確かめる
    root: Option<PathBuf>,
    units: Vec<Unit>,
}

#[derive(Default)]
struct Measured {
    report: DiskReport,
    targets: HashMap<String, Target>,
}

/// 計測には時間がかかるので、読み取りに使うものと結果を別々に守る。
#[derive(Default)]
pub struct Disk {
    scanner: Mutex<DiskScanner>,
    records: Mutex<RecordStore>,
    measured: Mutex<HashMap<DiskView, Measured>>,
    plan: Mutex<Option<Plan>>,
    last_plan: Mutex<u64>,
}

impl Service {
    pub fn disk_report(&self, view: DiskView) -> DiskReport {
        lock(&self.disk.measured)
            .get(&view)
            .map_or_else(DiskReport::default, |measured| measured.report.clone())
    }

    /// 容量を調べ直す。調べている間も、前の結果を表示できる。
    pub fn measure(&self, view: DiskView) -> DiskReport {
        {
            let mut measured = lock(&self.disk.measured);
            let report = &mut measured.entry(view).or_default().report;
            if report.scanning.is_some() {
                return report.clone();
            }
            report.scanning = Some(Progress::default());
        }
        // 途中で失敗しても「計測中」のまま残らないよう、終わりに必ず消す。
        let clear = ClearScanning(self, view);
        let homes = self.homes();
        let found = match view {
            DiskView::Storage => self.storage(&homes),
            DiskView::Memory => {
                let memories = lock(&self.disk.scanner).memories(&homes);
                memories.into_iter().map(memory_entry).collect()
            }
            DiskView::History => {
                let groups = lock(&self.disk.scanner).conversations(&homes);
                groups.into_iter().map(history_entry).collect()
            }
        };
        self.store_measured(view, found, &homes);
        drop(clear);
        self.disk_report(view)
    }

    fn store_measured(
        &self,
        view: DiskView,
        found: Vec<(DiskEntry, Option<Target>)>,
        homes: &HarnessHomes,
    ) {
        let mut entries = Vec::new();
        let mut targets = HashMap::new();
        for (entry, target) in found {
            if let Some(target) = target {
                targets.insert(entry.id.clone(), target);
            }
            entries.push(entry);
        }
        entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.id.cmp(&b.id)));
        let space = homes.claude.parent().and_then(free_space);
        let report = DiskReport {
            measured_at: Some((self.ports.now)()),
            entries,
            scanning: None,
            free: space.map(|(free, _)| free),
            total: space.map(|(_, total)| total),
        };
        lock(&self.disk.measured).insert(view, Measured { report, targets });
    }

    fn storage(&self, homes: &HarnessHomes) -> Vec<(DiskEntry, Option<Target>)> {
        let settings = self.settings();
        let mut found: Vec<_> = databases(homes)
            .into_iter()
            .map(|entry| (entry, None))
            .collect();
        if settings.t3_code {
            let worktrees = self.lock_monitor().t3_worktrees(homes);
            let entries = worktrees.into_iter().filter_map(worktree_entry);
            found.extend(entries.map(|entry| (entry, None)));
        }

        let harnesses: Vec<_> = [
            (Harness::ClaudeCode, settings.claude_code),
            (Harness::Codex, settings.codex),
        ]
        .into_iter()
        .filter_map(|(harness, enabled)| enabled.then_some(harness))
        .collect();
        let mut records = lock(&self.disk.records);
        records.refresh(homes, &harnesses, |progress| {
            if let Some(measured) = lock(&self.disk.measured).get_mut(&DiskView::Storage) {
                // 複数のスレッドから届くので、後戻りさせない。
                let done = measured.report.scanning.map_or(0, |known| known.done);
                measured.report.scanning = Some(Progress {
                    done: progress.done.max(done),
                    ..progress
                });
            }
        });
        // 会話メモリと会話履歴は別の画面で扱う。各ツールの設定も移動の対象にしない。
        let skip = [homes.claude.clone(), homes.codex.clone()];
        let created = records.created(&skip);
        found.extend(created.into_iter().map(|file| {
            let target = file.lock.is_none().then(|| Target::File(file.clone()));
            (created_entry(file), target)
        }));
        found
    }

    /// 行が指す場所。画面からはパスを受け取らず、計測した結果から引く。
    pub(crate) fn disk_location(&self, view: DiskView, entry_id: &str) -> Option<PathBuf> {
        let measured = lock(&self.disk.measured);
        let entries = &measured.get(&view)?.report.entries;
        let entry = entries.iter().find(|entry| entry.id == entry_id)?;
        Some(entry.location.clone())
    }

    /// 確認画面に出す内容を決め、移すときに比べるための控えを取る。
    pub fn plan_cleanup(&self, view: DiskView, entry_id: &str) -> Result<CleanupPlan, Error> {
        self.refuse_if_read_only()?;
        let target = lock(&self.disk.measured)
            .get(&view)
            .and_then(|measured| measured.targets.get(entry_id).cloned())
            .ok_or(Error::NotFound)?;
        let homes = self.homes();
        let mut in_use: Vec<(InUse, usize)> = Vec::new();
        let mut changed = false;
        let mut units = Vec::new();
        let mut root = None;
        match target {
            Target::Conversations(conversations) => {
                let usage = self.usage(&homes);
                for conversation in conversations {
                    root = Some(home_of(&homes, conversation.harness));
                    if let Some(reason) = usage.reason(&conversation) {
                        match in_use.iter_mut().find(|(known, _)| *known == reason) {
                            Some((_, count)) => *count += 1,
                            None => in_use.push((reason, 1)),
                        }
                        continue;
                    }
                    let paths = conversation.paths.clone();
                    units.push((Some(conversation), None, paths));
                }
            }
            Target::Folder(folder) => {
                let harness = if folder.starts_with(&homes.claude) {
                    Harness::ClaudeCode
                } else {
                    Harness::Codex
                };
                root = Some(home_of(&homes, harness));
                units.push((None, None, vec![folder]));
            }
            Target::File(created) => {
                let created = lock(&self.disk.records)
                    .recheck(&created)
                    .filter(|created| created.lock.is_none())
                    .ok_or(Error::NotFound)?;
                changed = created.changed;
                let paths = vec![created.path.clone()];
                units.push((None, Some(created), paths));
            }
        }

        let units: Vec<_> = units
            .into_iter()
            .filter(|(_, _, paths)| paths.iter().all(|path| is_inside(path, root.as_deref())))
            // 計測した後に消えたものは、対象に数えない。
            .filter_map(|(conversation, created, paths)| {
                Some(Unit {
                    stamps: stamps_of(&paths).ok()?,
                    conversation,
                    created,
                    paths,
                })
            })
            .collect();
        let id = {
            let mut last = lock(&self.disk.last_plan);
            *last += 1;
            *last
        };
        let plan = CleanupPlan {
            plan_id: id,
            entry_id: entry_id.to_owned(),
            count: units.len(),
            bytes: units
                .iter()
                .flat_map(|unit| unit.stamps.values())
                .map(|stamp| stamp.len)
                .sum(),
            in_use,
            changed,
        };
        *lock(&self.disk.plan) = Some(Plan {
            id,
            view,
            entry_id: entry_id.to_owned(),
            root,
            units,
        });
        Ok(plan)
    }

    /// 確認した内容のとおりに移す。控えは1回しか使えない。
    pub fn cleanup(&self, plan_id: u64) -> Result<CleanupResult, Error> {
        self.refuse_if_read_only()?;
        let plan = lock(&self.disk.plan)
            .take_if(|plan| plan.id == plan_id)
            .ok_or(Error::NotFound)?;
        let homes = self.homes();

        // 確認した後に使われ始めた会話を除き、残りが1つでも違えば何も移さない。
        let mut usage = self.usage(&homes);
        let mut result = CleanupResult::default();
        let units: Vec<_> = plan
            .units
            .into_iter()
            .filter(|unit| {
                let is_free = usage.is_free(unit);
                result.skipped += usize::from(!is_free);
                is_free
            })
            .collect();
        if !units.iter().all(|unit| self.is_unchanged(unit)) {
            result.aborted = true;
            return Ok(result);
        }

        for unit in &units {
            if usage.taken_at.elapsed() > FRESH {
                usage = self.usage(&homes);
            }
            let is_same = usage.is_free(unit)
                && self.is_unchanged(unit)
                && unit
                    .paths
                    .iter()
                    .all(|path| is_inside(path, plan.root.as_deref()));
            let moved = is_same
                && unit
                    .paths
                    .iter()
                    .all(|path| self.ports.trash.trash(path).is_ok());
            if moved {
                result.moved += 1;
            } else {
                result.failed += 1;
            }
        }

        if plan.view == DiskView::Storage {
            // 全ログを調べ直すと時間がかかるので、移した行だけを消す。
            if result.moved > 0
                && let Some(measured) = lock(&self.disk.measured).get_mut(&plan.view)
            {
                measured.targets.remove(&plan.entry_id);
                let entries = &mut measured.report.entries;
                entries.retain(|entry| entry.id != plan.entry_id);
            }
        } else {
            self.measure(plan.view);
        }
        Ok(result)
    }

    fn is_unchanged(&self, unit: &Unit) -> bool {
        let is_same_file = unit.created.as_ref().is_none_or(|created| {
            lock(&self.disk.records)
                .recheck(created)
                .is_some_and(|now| now.lock.is_none())
        });
        is_same_file && stamps_of(&unit.paths).is_ok_and(|now| now == unit.stamps)
    }

    fn usage(&self, homes: &HarnessHomes) -> Usage {
        let running = self.lock_monitor().running(homes);
        let is_active = |session: &&capataz_core::Session| {
            session.status.is_processing()
                || (session.status == Status::Waiting
                    && session.process.state != ProcessState::Ended)
        };
        Usage {
            active: self
                .snapshot()
                .sessions
                .iter()
                .filter(is_active)
                .map(|session| session.id.clone())
                .collect(),
            running,
            now: (self.ports.now)(),
            taken_at: Instant::now(),
        }
    }
}

struct ClearScanning<'a>(&'a Service, DiskView);

impl Drop for ClearScanning<'_> {
    fn drop(&mut self) {
        if let Some(measured) = lock(&self.0.disk.measured).get_mut(&self.1) {
            measured.report.scanning = None;
        }
    }
}

/// 会話が使用中かを判断する材料。
struct Usage {
    active: HashSet<String>,
    running: Running,
    now: Millis,
    taken_at: Instant,
}

impl Usage {
    fn is_free(&self, unit: &Unit) -> bool {
        unit.conversation
            .as_ref()
            .is_none_or(|conversation| self.reason(conversation).is_none())
    }

    fn reason(&self, conversation: &Conversation) -> Option<InUse> {
        let id = format!("{}:{}", conversation.harness.key(), conversation.session_id);
        if self.active.contains(&id) {
            return Some(InUse::Running);
        }
        // 確認した後に書き込まれたことにも気付けるよう、更新時刻は今のものを使う。
        let modified_at = conversation
            .paths
            .iter()
            .map(|path| size_of(path).modified_at)
            .max()
            .unwrap_or_default();
        let Some(table) = &self.running.table else {
            return Some(InUse::Unknown);
        };
        match conversation.harness {
            Harness::ClaudeCode => match &self.running.claude {
                Some(records) => {
                    let mut own = records
                        .iter()
                        .filter(|record| record.session_id == conversation.session_id);
                    if own.any(|record| recorded_process(record, table).is_some()) {
                        return Some(InUse::Running);
                    }
                }
                None if self.now - modified_at < UNSURE => return Some(InUse::Unknown),
                None => {}
            },
            Harness::Codex => {
                let resumed: Vec<_> = table
                    .iter()
                    .filter(|process| is_codex(process))
                    .filter(|process| process.args.iter().any(|arg| arg == "resume"))
                    .collect();
                // 再開しただけでは、会話は更新されない。
                if resumed
                    .iter()
                    .any(|process| process.args.contains(&conversation.session_id))
                {
                    return Some(InUse::Running);
                }
                // どのスレッドを開いているかは分からないので、起動後に更新されたものを除く。
                let oldest = table
                    .iter()
                    .filter(|process| is_codex(process))
                    .map(|process| process.started_at)
                    .min();
                if oldest.is_some_and(|started_at| modified_at >= started_at) {
                    return Some(InUse::Running);
                }
                // 一覧から選んで再開したときは、どの会話を開いたか分からない。
                if resumed
                    .iter()
                    .any(|process| !process.args.iter().any(|arg| is_uuid(arg)))
                {
                    return Some(InUse::Unknown);
                }
            }
        }
        (self.now - modified_at < RECENT).then_some(InUse::Recent)
    }
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

fn home_of(homes: &HarnessHomes, harness: Harness) -> PathBuf {
    match harness {
        Harness::ClaudeCode => homes.claude.join("projects"),
        Harness::Codex => homes.codex.clone(),
    }
}

/// リンクを解決しても `root` の中にあるか。リンクそのものは認めない。
fn is_inside(path: &Path, root: Option<&Path>) -> bool {
    let check = || -> io::Result<bool> {
        if std::fs::symlink_metadata(path)?.is_symlink() {
            return Ok(false);
        }
        let real = path.canonicalize()?;
        match root {
            Some(root) => {
                let root = root.canonicalize()?;
                Ok(real != root && real.starts_with(root))
            }
            // 作成したファイルは、記録したときにリンクを解決してある。
            None => Ok(real == path),
        }
    };
    check().unwrap_or(false)
}

fn parts(mut parts: Vec<DiskPart>) -> (Vec<DiskPart>, usize) {
    let count = parts.len();
    parts.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    parts.truncate(MAX_PARTS);
    (parts, count)
}

fn memory_entry(memory: Memory) -> (DiskEntry, Option<Target>) {
    let sizes = memory.parts.iter().map(|(_, size)| size);
    let bytes = sizes.clone().map(|size| size.bytes).sum();
    let modified_at = sizes.map(|size| size.modified_at).max();
    let list = memory.parts.iter().map(|(name, size)| DiskPart {
        name: name.clone(),
        bytes: size.bytes,
    });
    let (parts, count) = parts(list.collect());
    let entry = DiskEntry {
        id: format!("memory:{}", memory.location.display()),
        source: memory.harness.into(),
        kind: DiskKind::Memory,
        path: memory.cwd,
        location: memory.location.clone(),
        title: None,
        bytes,
        modified_at,
        parts,
        count,
        lock: None,
    };
    (entry, Some(Target::Folder(memory.location)))
}

fn history_entry(group: ConversationGroup) -> (DiskEntry, Option<Target>) {
    let sizes = group.conversations.iter().map(|one| one.size);
    let list = group.conversations.iter().map(|one| DiskPart {
        name: one.name.clone(),
        bytes: one.size.bytes,
    });
    let (bytes, modified_at) = (
        sizes.clone().map(|size| size.bytes).sum(),
        sizes.map(|size| size.modified_at).max(),
    );
    let (parts, count) = parts(list.collect());
    let entry = DiskEntry {
        id: format!("history:{}:{}", group.harness.key(), group.key),
        source: group.harness.into(),
        kind: DiskKind::History,
        path: group.cwd,
        location: group.location,
        title: None,
        bytes,
        modified_at,
        parts,
        count,
        lock: None,
    };
    (entry, Some(Target::Conversations(group.conversations)))
}

fn created_entry(file: Created) -> DiskEntry {
    DiskEntry {
        id: format!("file:{}", file.path.display()),
        source: file.harness.into(),
        kind: DiskKind::CreatedFile,
        path: Some(file.path.clone()),
        location: file.path,
        title: file
            .title
            .as_deref()
            .and_then(display_line)
            .map(|title| mask(&title)),
        bytes: file.bytes,
        modified_at: Some(file.modified_at),
        parts: Vec::new(),
        count: 0,
        lock: file.lock,
    }
}

/// T3 Code が作った作業ツリー。
fn worktree_entry((path, title): (PathBuf, Option<String>)) -> Option<DiskEntry> {
    let size = size_of(&path);
    (size.files > 0).then(|| DiskEntry {
        id: format!("folder:{}", path.display()),
        source: DiskSource::T3Code,
        kind: DiskKind::CreatedFolder,
        path: Some(path.clone()),
        location: path,
        title: title
            .as_deref()
            .and_then(display_line)
            .map(|title| mask(&title)),
        bytes: size.bytes,
        modified_at: Some(size.modified_at),
        parts: Vec::new(),
        count: 0,
        lock: Some(DiskLock::Worktree),
    })
}

/// Codex の SQLite。本体と `-wal`、`-shm` をまとめて1件にする。
fn databases(homes: &HarnessHomes) -> Vec<DiskEntry> {
    let files = std::fs::read_dir(&homes.codex)
        .into_iter()
        .flatten()
        .flatten();
    let mut names: Vec<_> = files
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
        .iter()
        .filter(|name| name.ends_with(".sqlite"))
        .map(|name| {
            let mut bytes = 0;
            let mut modified_at = None;
            let mut list = Vec::new();
            for suffix in ["", "-wal", "-shm"] {
                let name = format!("{name}{suffix}");
                if names.contains(&name) {
                    let size = size_of(&homes.codex.join(&name));
                    bytes += size.bytes;
                    modified_at = modified_at.max(Some(size.modified_at));
                    list.push(DiskPart {
                        name,
                        bytes: size.bytes,
                    });
                }
            }
            let location = homes.codex.join(name);
            DiskEntry {
                id: format!("sqlite:{}", location.display()),
                source: DiskSource::Codex,
                kind: DiskKind::Sqlite,
                path: Some(location.clone()),
                location,
                title: None,
                bytes,
                modified_at,
                count: list.len(),
                parts: list,
                lock: Some(DiskLock::Database),
            }
        })
        .collect()
}
