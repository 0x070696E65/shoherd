//! 容量の計測と、ゴミ箱への移動。移動の仕様は specs/Trash.tla

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use shoherd_adapters::{
    CommandStore, Conversation, ConversationGroup, DiskScanner, HarnessHomes, MadeFolder, Memory,
    ProcessInfo, Stamps, Tally, ToolData, children_of, conversation_at, conversation_stamps,
    folder_stamp, free_space, is_agy, is_codex, size_of, stamps_of, tool_data,
};
use shoherd_core::{
    CleanupPlan, CleanupResult, DiskEntry, DiskFolder, DiskKind, DiskLock, DiskPart, DiskReport,
    DiskSource, DiskView, Harness, InUse, Millis, ProcessState, Progress, Status, display_line,
    mask,
};

use crate::folders::uses_folder;
use crate::monitor::Running;
use crate::open::{DiskPlace, opened_with};
use crate::processes::{is_opencode_screen, recorded_process};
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
    Memory { folder: PathBuf, root: PathBuf },
    Made(MadeFolder),
}

impl Target {
    /// 内訳の1つだけにする。会話のほかは、分けて移せない。
    ///
    /// 元に戻せない OpenCode の会話は、逆に、まとめて消せない。
    fn only(&self, part: Option<&str>) -> Option<Self> {
        let (conversations, name) = match (self, part) {
            (Self::Conversations(conversations), Some(name)) => (conversations, name),
            (Self::Conversations(all), None) if all.iter().any(is_permanent) => return None,
            (_, None) => return Some(self.clone()),
            (_, Some(_)) => return None,
        };
        let one = conversations.iter().find(|one| one.name == name)?;
        Some(Self::Conversations(vec![one.clone()]))
    }
}

/// ゴミ箱に移せず、完全に消える会話か。会話ごとのファイルがない。
fn is_permanent(conversation: &Conversation) -> bool {
    conversation.harness == Harness::OpenCode
}

/// まとめて移す1件。会話なら、ログと同じ名前のフォルダも含む。
struct Unit {
    content: Content,
    paths: Vec<PathBuf>,
    /// `paths` がこの中にあることを、移す直前にも確かめる
    root: Option<PathBuf>,
    stamps: Stamps,
}

enum Content {
    Conversation(Conversation),
    Memory,
    Made(MadeFolder),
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
    pub(crate) scanner: Mutex<DiskScanner>,
    commands: Mutex<CommandStore>,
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
        let tell = |progress| {
            if let Some(measured) = lock(&self.disk.measured).get_mut(&DiskView::Storage) {
                measured.report.scanning = Some(progress);
            }
        };
        let tally = Tally::new(&tell);
        // ログを読み終えるまで、調べるフォルダの数は分からない。先に全部を終えたように見えないよう、
        // 結果をまとめるまでを1件と数えておく。
        tally.expect(1);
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
        if settings.opencode {
            sources.push(DiskSource::OpenCode);
        }
        if settings.t3_code {
            sources.push(DiskSource::T3Code);
        }
        if settings.cmux {
            sources.push(DiskSource::Cmux);
        }
        if settings.orca {
            sources.push(DiskSource::Orca);
        }
        let home = self.ports.home.clone().unwrap_or_default();
        let mut worktrees: Vec<_> = if settings.t3_code {
            let worktrees = self.lock_monitor().t3_worktrees(homes).into_iter();
            worktrees
                .filter_map(|(path, title)| MadeFolder::t3_worktree(&path, title))
                .collect()
        } else {
            Vec::new()
        };
        tally.expect(worktrees.len());
        let harnesses: Vec<_> = [
            (Harness::ClaudeCode, settings.claude_code),
            (Harness::Codex, settings.codex),
        ]
        .into_iter()
        .filter_map(|(harness, enabled)| enabled.then_some(harness))
        .collect();
        // エージェントメモリと会話履歴は別の画面で扱う。各ツールの設定も移動の対象にしない。
        let tools = [
            Harness::ClaudeCode,
            Harness::Codex,
            Harness::Agy,
            Harness::Grok,
            Harness::OpenCode,
        ];
        let skip = tools.iter().flat_map(|harness| homes.of(*harness));
        let skip: Vec<_> = skip
            .chain(homes.t3.iter().chain(&homes.orca).map(PathBuf::as_path))
            .map(Path::to_owned)
            .collect();
        let (tools, folders) = thread::scope(|scope| {
            let tools = scope.spawn(|| tool_data(homes, &home, &sources, &tally));
            let mut commands = lock(&self.disk.commands);
            commands.refresh(homes, &home, &harnesses, &tally);
            MadeFolder::measure(&mut worktrees, &tally);
            let folders = commands.folders(&skip, &tally);
            (tools.join().expect("途中で止まる処理はない"), folders)
        });
        worktrees.retain(|folder| folder.size.files > 0);
        let tools = tools.into_iter().map(|data| (tool_entry(data), None));
        let folders = worktrees.into_iter().chain(folders).map(made_entry);
        tools.chain(folders).collect()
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
        match measured.targets.get(entry_id) {
            // 会話のファイルは、行の保存先とは別のフォルダにあることがある。
            Some(Target::Conversations(conversations)) => {
                let one = conversations.iter().find(|one| one.name == *name)?;
                one.paths.first().cloned()
            }
            Some(Target::Made(folder)) => inside(&folder.path, name),
            _ => {
                let part = entry.parts.iter().find(|part| part.name == *name)?;
                Some(entry.location.join(&part.name))
            }
        }
    }

    /// メモリのファイル。調べた後にリンクへ置き換えられたものは認めない。
    pub(crate) fn memory_file(&self, entry_id: &str, name: &str) -> Option<PathBuf> {
        let place = DiskPlace::Part(name.to_owned());
        let path = self.disk_location(DiskView::Memory, entry_id, &place)?;
        let measured = lock(&self.disk.measured);
        let Target::Memory { folder, .. } =
            measured.get(&DiskView::Memory)?.targets.get(entry_id)?
        else {
            return None;
        };
        (is_inside(&path, Some(folder)) && is_text_file(&path)).then_some(path)
    }

    /// エージェントが作ったフォルダの中の1段分。`part` は、そのフォルダからの場所で、空なら直下。
    pub fn disk_folder(&self, entry_id: &str, part: &str) -> Result<DiskFolder, Error> {
        let place = DiskPlace::Part(part.to_owned());
        let folder = self
            .disk_location(DiskView::Storage, entry_id, &place)
            .ok_or(Error::NotFound)?;
        level(&folder)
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
        let mut found = Vec::new();
        match target {
            Target::Conversations(conversations) => {
                for conversation in conversations {
                    let paths = conversation.paths.clone();
                    let root = Some(conversation.root.clone());
                    found.push((Content::Conversation(conversation), paths, root));
                }
            }
            Target::Memory { folder, root } => {
                found.push((Content::Memory, vec![folder], Some(root)));
            }
            Target::Made(folder) => {
                if !folder.is_same() {
                    return Err(Error::NotFound);
                }
                let paths = vec![folder.path.clone()];
                found.push((Content::Made(folder), paths, None));
            }
        }

        let usage = self.usage(&homes);
        let mut in_use: Vec<(InUse, usize)> = Vec::new();
        let mut units = Vec::new();
        for (content, paths, root) in found {
            if let Some(reason) = usage.reason(&content) {
                match in_use.iter_mut().find(|(known, _)| *known == reason) {
                    Some((_, count)) => *count += 1,
                    None => in_use.push((reason, 1)),
                }
                continue;
            }
            // 計測した後に消えたものは、対象に数えない。
            if paths.iter().all(|path| is_inside(path, root.as_deref()))
                && let Ok(stamps) = stamps(&content, &paths)
            {
                units.push(Unit {
                    content,
                    paths,
                    root,
                    stamps,
                });
            }
        }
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
                let is_free = usage.reason(&unit.content).is_none();
                result.skipped += usize::from(!is_free);
                is_free
            })
            .collect();
        if !units.iter().all(is_unchanged) {
            result.aborted = true;
            return Ok(result);
        }

        for unit in &units {
            if usage.taken_at.elapsed() > FRESH {
                usage = self.usage(&homes);
            }
            let is_same = usage.reason(&unit.content).is_none()
                && is_unchanged(unit)
                && unit
                    .paths
                    .iter()
                    .all(|path| is_inside(path, unit.root.as_deref()));
            if is_same && self.remove(unit) {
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

    fn remove(&self, unit: &Unit) -> bool {
        match &unit.content {
            Content::Conversation(conversation) if is_permanent(conversation) => {
                let tool = self.account(conversation.harness, None);
                tool.is_some_and(|tool| self.ports.agent.forget(&tool, &conversation.session_id))
            }
            _ => {
                let mut paths = unit.paths.iter();
                paths.all(|path| self.ports.trash.trash(path).is_ok())
            }
        }
    }

    fn usage(&self, homes: &HarnessHomes) -> Usage {
        let running = self.lock_monitor().running(homes);
        let is_active = |session: &&shoherd_core::Session| {
            session.status.is_processing()
                || (session.status == Status::Waiting
                    && session.process.state != ProcessState::Ended)
        };
        let snapshot = self.snapshot();
        let active: Vec<_> = snapshot.sessions.iter().filter(is_active).collect();
        Usage {
            active: active.iter().map(|session| session.id.clone()).collect(),
            workplaces: active
                .iter()
                .filter_map(|session| session.cwd.as_ref()?.canonicalize().ok())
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

fn stamps(content: &Content, paths: &[PathBuf]) -> io::Result<Stamps> {
    match content {
        Content::Made(folder) => folder_stamp(&folder.path),
        Content::Conversation(conversation) => conversation_stamps(conversation),
        Content::Memory => stamps_of(paths),
    }
}

fn is_unchanged(unit: &Unit) -> bool {
    let is_same_folder = match &unit.content {
        Content::Made(folder) => folder.is_same(),
        Content::Conversation(_) | Content::Memory => true,
    };
    is_same_folder && stamps(&unit.content, &unit.paths).is_ok_and(|now| now == unit.stamps)
}

/// 使用中かを判断する材料。
struct Usage {
    active: HashSet<String>,
    /// 進行中か確認待ちのセッションの、作業フォルダ
    workplaces: Vec<PathBuf>,
    running: Running,
    now: Millis,
    taken_at: Instant,
}

impl Usage {
    fn reason(&self, content: &Content) -> Option<InUse> {
        match content {
            Content::Conversation(conversation) => self.conversation(conversation),
            Content::Memory => None,
            Content::Made(folder) => {
                let mut workplaces = self.workplaces.iter();
                let is_used = workplaces.any(|place| place.starts_with(&folder.project))
                    || uses_folder(&self.running, folder);
                is_used.then_some(InUse::Project)
            }
        }
    }

    fn conversation(&self, conversation: &Conversation) -> Option<InUse> {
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
        // 会話ログか、会話の DB を開いたままにしているプロセス。
        let is_holder = |process: &ProcessInfo| {
            let mut open = process.conversations.iter();
            open.any(|id| *id == conversation.session_id || conversation.children.contains(id))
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
                if table.iter().any(is_holder) {
                    return Some(InUse::Running);
                }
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
            Harness::OpenCode => {
                if opened_with(&conversation.session_id, table).is_some() {
                    return Some(InUse::Running);
                }
                // 画面は会話を切り替えられるので、どれを開いているかは分からない。
                if table.iter().any(is_opencode_screen) {
                    return Some(InUse::Unknown);
                }
            }
            Harness::Agy | Harness::Grok => {
                if table.iter().any(is_holder) {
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
            // 作ったフォルダは、見つけたときにリンクを解決してある。
            None => Ok(real == path),
        }
    };
    check().unwrap_or(false)
}

/// `folder` の中の1段分。
pub(crate) fn level(folder: &Path) -> Result<DiskFolder, Error> {
    // リンクはたどらない。
    if !folder.canonicalize().is_ok_and(|real| real == folder) {
        return Err(Error::NotFound);
    }
    let children = children_of(folder)?.into_iter().map(|child| DiskPart {
        name: child.name + if child.is_folder { "/" } else { "" },
        title: None,
        bytes: child.size.allocated,
        modified_at: (child.size.files > 0).then_some(child.size.modified_at),
        editable: false,
    });
    let (mut parts, count) = parts(children.collect());
    for part in &mut parts {
        part.editable = is_text_file(&folder.join(&part.name));
    }
    Ok(DiskFolder { parts, count })
}

/// `folder` の中の場所。`..` や途中のリンクで、外に出るものは認めない。
pub(crate) fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = Path::new(name);
    let mut components = name.components();
    if !components.all(|component| matches!(component, Component::Normal(_))) {
        return None;
    }
    let holder = folder.join(name.parent().unwrap_or(name));
    let is_real = holder.canonicalize().is_ok_and(|real| real == holder);
    is_real.then(|| folder.join(name))
}

/// 中身は読まず、名前で決める。書類のフォルダなどでは、読むだけで OS が許可を求める。
pub(crate) fn is_text_file(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    path.is_file() && !BINARY.contains(&extension.to_lowercase().as_str())
}

pub(crate) fn parts(mut parts: Vec<DiskPart>) -> (Vec<DiskPart>, usize) {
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
        title: None,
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
        is_shared: memory.is_shared,
        location: memory.location.clone(),
        title: None,
        bytes,
        modified_at,
        parts,
        count,
        lock: None,
        folder: None,
    };
    let target = Target::Memory {
        folder: memory.location,
        root: memory.root,
    };
    (entry, Some(target))
}

fn history_entry(group: ConversationGroup) -> (DiskEntry, Option<Target>) {
    let is_locked = group.conversations.iter().any(is_permanent);
    let sizes = group.conversations.iter().map(|one| one.size);
    let list = group.conversations.iter().map(|one| DiskPart {
        name: one.name.clone(),
        // 会話ごとのファイルがあるものは、開く場所が分かるよう、ファイルの名前で見せる。
        title: one
            .title
            .as_deref()
            .filter(|_| is_permanent(one))
            .and_then(display_line)
            .map(|title| mask(&title)),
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
        is_shared: false,
        location: group.location,
        title: None,
        bytes,
        modified_at,
        parts,
        count,
        lock: is_locked.then_some(DiskLock::OneByOne),
        folder: None,
    };
    let target = Target::Conversations(group.conversations);
    (entry, Some(target))
}

fn made_entry(folder: MadeFolder) -> (DiskEntry, Option<Target>) {
    let title = folder.title.as_deref().and_then(display_line);
    let entry = DiskEntry {
        id: format!("folder:{}", folder.path.display()),
        source: folder.source,
        kind: DiskKind::CreatedFolder,
        path: Some(folder.path.clone()),
        has_no_project: false,
        is_shared: false,
        location: folder.path.clone(),
        title: title.map(|title| mask(&title)),
        bytes: folder.size.allocated,
        modified_at: Some(folder.size.modified_at),
        parts: Vec::new(),
        count: 0,
        lock: None,
        folder: Some(folder.kind),
    };
    (entry, Some(Target::Made(folder)))
}

/// ツールが自分で管理しているデータ。この画面からは移さない。
fn tool_entry(data: ToolData) -> DiskEntry {
    let is_database = data.kind == DiskKind::Sqlite;
    let (list, count) = parts(
        data.parts
            .into_iter()
            .map(|(path, bytes)| DiskPart {
                name: path.display().to_string(),
                title: None,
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
        is_shared: false,
        location: data.location,
        title: None,
        bytes: data.bytes,
        modified_at: Some(data.modified_at),
        parts: list,
        count,
        lock: Some(if is_database {
            DiskLock::Database
        } else {
            DiskLock::Managed
        }),
        folder: None,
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

    #[cfg(unix)]
    #[test]
    fn places_outside_the_folder_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let folder = home.join("made");
        std::fs::create_dir_all(folder.join("a/b")).unwrap();
        std::fs::create_dir(home.join("secret")).unwrap();
        std::os::unix::fs::symlink(home.join("secret"), folder.join("link")).unwrap();

        for name in ["", "a/", "a/b/", "a/b/file", "link"] {
            assert_eq!(inside(&folder, name), Some(folder.join(name)), "{name}");
        }
        let outside = home.join("secret").display().to_string();
        for name in ["..", "a/../..", "../secret", "link/file", &outside] {
            assert_eq!(inside(&folder, name), None, "{name}");
        }
    }
}
