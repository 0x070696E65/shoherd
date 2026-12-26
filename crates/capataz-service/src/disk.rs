//! 容量の計測と、ゴミ箱への移動。移動の仕様は specs/Trash.tla

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use capataz_adapters::{
    Conversation, ConversationGroup, Created, DiskScanner, HarnessHomes, Memory, RecordStore,
    Stamps, ToolData, conversation_at, free_space, is_agy, is_codex, size_of, stamps_of, tool_data,
};
use capataz_core::{
    CleanupPlan, CleanupResult, DiskEntry, DiskKind, DiskLock, DiskPart, DiskReport, DiskSource,
    DiskView, Harness, InUse, Millis, ProcessState, Progress, Status, display_line, mask,
};

use crate::monitor::Running;
use crate::open::DiskPlace;
use crate::processes::recorded_process;
use crate::service::{Error, Service, lock};

/// 画面に渡す内訳の件数。会話は1件ずつ移せるので、ほとんどの場合に全部を渡せる数にする。
const MAX_PARTS: usize = 1000;
/// 実行中の記録を読めないときに、使用中かもしれないとみなす期間。
const UNSURE: Millis = 24 * 60 * 60_000;
/// 使用中かを調べた結果を使い回してよい時間。
const FRESH: Duration = Duration::from_millis(500);

/// テキストエディタで開いても読めない、よくある拡張子。
#[rustfmt::skip]
const BINARY: [&str; 54] = [
    "7z", "avi", "bin", "blend", "bmp", "class", "db", "dll", "dmg", "doc", "docx", "dylib", "exe",
    "fbx", "flac", "gif", "glb", "gz", "heic", "icns", "ico", "jar", "jpeg", "jpg", "m4a", "mov",
    "mp3", "mp4", "o", "ogg", "otf", "parquet", "pb", "pck", "pdf", "pkg", "png", "ppt", "pptx",
    "psd", "pyc", "so", "sqlite", "tar", "tgz", "ttf", "wasm", "wav", "webm", "webp", "woff2",
    "xlsx", "zip", "zst",
];

/// 1行分の、ゴミ箱に移せるもの。
#[derive(Clone)]
enum Target {
    Conversations(Vec<Conversation>),
    Folder(PathBuf),
    File(Created),
}

impl Target {
    /// 内訳の1つだけにする。会話のほかは、分けて移せない。
    fn only(&self, part: Option<&str>) -> Option<Self> {
        let Some(name) = part else {
            return Some(self.clone());
        };
        let Self::Conversations(conversations) = self else {
            return None;
        };
        let one = conversations.iter().find(|one| one.name == name)?;
        Some(Self::Conversations(vec![one.clone()]))
    }
}

/// まとめて移す1件。会話なら、ログと同じ名前のフォルダ。
struct Unit {
    conversation: Option<Conversation>,
    created: Option<Created>,
    paths: Vec<PathBuf>,
    /// `paths` がこの中にあることを、移す直前にも確かめる
    root: Option<PathBuf>,
    stamps: Stamps,
}

struct Plan {
    id: u64,
    /// 容量の画面の行。一覧のセッションから移すときは `None`
    row: Option<(DiskView, String)>,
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
        let mut sources = Vec::new();
        if settings.claude_code {
            sources.extend([DiskSource::ClaudeCode, DiskSource::ClaudeDesktop]);
        }
        if settings.codex {
            sources.push(DiskSource::Codex);
        }
        if settings.agy {
            sources.push(DiskSource::Agy);
        }
        if settings.grok {
            sources.push(DiskSource::Grok);
        }
        if settings.t3_code {
            sources.push(DiskSource::T3Code);
        }
        if settings.cmux {
            sources.push(DiskSource::Cmux);
        }
        let home = self.ports.home.clone().unwrap_or_default();
        let mut found: Vec<_> = tool_data(homes, &home, &sources)
            .into_iter()
            .map(|data| (tool_entry(data), None))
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
        // エージェントメモリと会話履歴は別の画面で扱う。各ツールの設定も移動の対象にしない。
        let tools = [
            Harness::ClaudeCode,
            Harness::Codex,
            Harness::Agy,
            Harness::Grok,
        ];
        let skip = tools.iter().flat_map(|harness| homes.of(*harness));
        let skip: Vec<_> = skip.chain([&*homes.t3]).map(Path::to_owned).collect();
        // Git で管理しているものと、別のファイルに置き換わったものは、片付ける対象ではない。
        let created = records
            .created(&skip)
            .into_iter()
            .filter(|file| !matches!(file.lock, Some(DiskLock::Tracked | DiskLock::Replaced)));
        found.extend(created.map(|file| {
            let target = file.lock.is_none().then(|| Target::File(file.clone()));
            (created_entry(file), target)
        }));
        found
    }

    /// 行が指す場所。画面からはパスを受け取らず、計測した結果から引く。
    pub(crate) fn disk_location(
        &self,
        view: DiskView,
        entry_id: &str,
        place: &DiskPlace,
    ) -> Option<PathBuf> {
        let measured = lock(&self.disk.measured);
        let measured = measured.get(&view)?;
        let mut entries = measured.report.entries.iter();
        let entry = entries.find(|entry| entry.id == entry_id)?;
        let name = match place {
            // 保存先は、どのディレクトリの行でも同じ場所になることがある。
            DiskPlace::Shown => return entry.path.clone().or(Some(entry.location.clone())),
            DiskPlace::Storage => return Some(entry.location.clone()),
            DiskPlace::Part(name) => name,
        };
        // 会話のファイルは、行の保存先とは別のフォルダにあることがある。
        if let Some(Target::Conversations(conversations)) = measured.targets.get(entry_id) {
            let one = conversations.iter().find(|one| one.name == *name)?;
            return one.paths.first().cloned();
        }
        let part = entry.parts.iter().find(|part| part.name == *name)?;
        Some(entry.location.join(&part.name))
    }

    /// 容量の画面の行について、確認画面に出す内容を決める。
    ///
    /// `part` は内訳の名前。渡すと、行の中のその会話だけを移す。
    pub fn plan_cleanup(
        &self,
        view: DiskView,
        entry_id: &str,
        part: Option<&str>,
    ) -> Result<CleanupPlan, Error> {
        self.refuse_if_read_only()?;
        let target = lock(&self.disk.measured)
            .get(&view)
            .and_then(|measured| measured.targets.get(entry_id))
            .and_then(|target| target.only(part))
            .ok_or(Error::NotFound)?;
        self.plan(target, Some((view, entry_id.to_owned())))
    }

    /// 一覧のセッション1件について、確認画面に出す内容を決める。
    pub fn plan_conversation(&self, id: &str) -> Result<CleanupPlan, Error> {
        self.refuse_if_read_only()?;
        let session = self.session(id)?;
        let homes = self.homes();
        let logs = self.lock_monitor().logs_of(id);
        let conversations: Vec<_> = logs
            .iter()
            .filter_map(|log| conversation_at(&homes, session.harness, log))
            // ファイル名と中の ID が違えば、使用中かを正しく調べられない。
            .filter(|conversation| conversation.session_id == session.session_id)
            .collect();
        if conversations.is_empty() {
            return Err(Error::NotFound);
        }
        self.plan(Target::Conversations(conversations), None)
    }

    /// 移すときに比べるための控えを取る。
    fn plan(&self, target: Target, row: Option<(DiskView, String)>) -> Result<CleanupPlan, Error> {
        let homes = self.homes();
        let mut in_use: Vec<(InUse, usize)> = Vec::new();
        let mut changed = false;
        let mut units = Vec::new();
        match target {
            Target::Conversations(conversations) => {
                let usage = self.usage(&homes);
                for conversation in conversations {
                    if let Some(reason) = usage.reason(&conversation) {
                        match in_use.iter_mut().find(|(known, _)| *known == reason) {
                            Some((_, count)) => *count += 1,
                            None => in_use.push((reason, 1)),
                        }
                        continue;
                    }
                    let paths = conversation.paths.clone();
                    let root = Some(conversation.root.clone());
                    units.push((Some(conversation), None, paths, root));
                }
            }
            Target::Folder(folder) => {
                let mut claude = homes.of(Harness::ClaudeCode);
                let root = match claude.find(|home| folder.starts_with(home)) {
                    Some(home) => home.join("projects"),
                    None => homes.holding(Harness::Codex, &folder).to_owned(),
                };
                units.push((None, None, vec![folder], Some(root)));
            }
            Target::File(created) => {
                let created = lock(&self.disk.records)
                    .recheck(&created)
                    .filter(|created| created.lock.is_none())
                    .ok_or(Error::NotFound)?;
                changed = created.changed;
                let paths = vec![created.path.clone()];
                units.push((None, Some(created), paths, None));
            }
        }

        let units: Vec<_> = units
            .into_iter()
            .filter(|(_, _, paths, root)| {
                let mut paths = paths.iter();
                paths.all(|path| is_inside(path, root.as_deref()))
            })
            // 計測した後に消えたものは、対象に数えない。
            .filter_map(|(conversation, created, paths, root)| {
                Some(Unit {
                    stamps: stamps_of(&paths).ok()?,
                    conversation,
                    created,
                    paths,
                    root,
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
            count: units.len(),
            bytes: units
                .iter()
                .flat_map(|unit| unit.stamps.values())
                .map(|stamp| stamp.len)
                .sum(),
            in_use,
            changed,
        };
        *lock(&self.disk.plan) = Some(Plan { id, row, units });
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
                    .all(|path| is_inside(path, unit.root.as_deref()));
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

        match plan.row {
            Some((view @ DiskView::Storage, entry_id)) => {
                // 全ログを調べ直すと時間がかかるので、移した行だけを消す。
                if result.moved > 0
                    && let Some(measured) = lock(&self.disk.measured).get_mut(&view)
                {
                    measured.targets.remove(&entry_id);
                    let entries = &mut measured.report.entries;
                    entries.retain(|entry| entry.id != entry_id);
                }
            }
            Some((view, _)) => {
                self.measure(view);
            }
            None => {
                self.reflect();
                // まだ開いていない画面のために、全体を調べることはしない。
                if self.disk_report(DiskView::History).measured_at.is_some() {
                    self.measure(DiskView::History);
                }
            }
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
        let mut ids = std::iter::once(&conversation.session_id).chain(&conversation.children);
        let key = conversation.harness.key();
        if ids.any(|id| self.active.contains(&format!("{key}:{id}"))) {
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
            Harness::Agy | Harness::Grok => {
                let is_own = |id: &String| {
                    *id == conversation.session_id || conversation.children.contains(id)
                };
                let mut processes = table.iter();
                if processes.any(|process| process.conversations.iter().any(is_own)) {
                    return Some(InUse::Running);
                }
                // T3 Code のサーバーは、開いた会話をずっと開いたままにするとは限らない。
                let servers = table.iter().filter(|process| is_agy(process));
                let mut servers =
                    servers.filter(|process| process.args.iter().any(|arg| arg == "acp"));
                if conversation.root.ends_with("antigravity-acp")
                    && servers.any(|process| modified_at >= process.started_at)
                {
                    return Some(InUse::Running);
                }
            }
        }
        // 開いて閉じただけでも書き足されるので、更新されたばかりでも断らない。
        None
    }
}

fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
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

/// 中身は読まず、名前で決める。書類のフォルダなどでは、読むだけで OS が許可を求める。
fn is_text_file(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    path.is_file() && !BINARY.contains(&extension.to_lowercase().as_str())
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
        modified_at: None,
        editable: is_text_file(&memory.location.join(name)),
    });
    let (parts, count) = parts(list.collect());
    let entry = DiskEntry {
        id: format!("memory:{}", memory.location.display()),
        source: memory.harness.into(),
        kind: DiskKind::Memory,
        path: memory.cwd,
        has_no_project: false,
        location: memory.location.clone(),
        title: None,
        bytes,
        modified_at,
        editable: false,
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
        modified_at: Some(one.size.modified_at),
        editable: one.paths.first().is_some_and(|path| is_text_file(path)),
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
        has_no_project: group.has_no_project,
        location: group.location,
        title: None,
        bytes,
        modified_at,
        editable: false,
        parts,
        count,
        lock: None,
    };
    (entry, Some(Target::Conversations(group.conversations)))
}

fn created_entry(file: Created) -> DiskEntry {
    DiskEntry {
        editable: is_text_file(&file.path),
        id: format!("file:{}", file.path.display()),
        source: file.harness.into(),
        kind: DiskKind::CreatedFile,
        path: Some(file.path.clone()),
        has_no_project: false,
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
        has_no_project: false,
        location: path,
        title: title
            .as_deref()
            .and_then(display_line)
            .map(|title| mask(&title)),
        bytes: size.bytes,
        modified_at: Some(size.modified_at),
        editable: false,
        parts: Vec::new(),
        count: 0,
        lock: Some(DiskLock::Worktree),
    })
}

/// ツールが自分で管理しているデータ。この画面からは移さない。
fn tool_entry(data: ToolData) -> DiskEntry {
    let is_database = data.kind == DiskKind::Sqlite;
    let (list, count) = parts(
        data.parts
            .into_iter()
            .map(|(path, bytes)| DiskPart {
                name: path.display().to_string(),
                bytes,
                modified_at: None,
                // ツールが使っている途中のデータなので、書き換えさせない。
                editable: false,
            })
            .collect(),
    );
    DiskEntry {
        id: format!("tool:{:?}:{:?}", data.source, data.kind),
        source: data.source,
        kind: data.kind,
        path: None,
        has_no_project: false,
        location: data.location,
        title: None,
        bytes: data.bytes,
        modified_at: Some(data.modified_at),
        editable: false,
        parts: list,
        count,
        lock: Some(if is_database {
            DiskLock::Database
        } else {
            DiskLock::Managed
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_that_can_be_read_open_in_an_editor() {
        let dir = tempfile::tempdir().unwrap();
        let is_text = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "").unwrap();
            is_text_file(&path)
        };
        for name in ["a.jsonl", "a.md", "Makefile", "a.b.rs"] {
            assert!(is_text(name), "{name}");
        }
        for name in ["a.jsonl.zst", "a.db", "a.pb", "a.PNG"] {
            assert!(!is_text(name), "{name}");
        }
        assert!(!is_text_file(dir.path()));
    }
}
