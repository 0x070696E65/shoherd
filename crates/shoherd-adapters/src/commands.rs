//! 会話ログから、エージェントがコマンドを動かした時間と場所を取り出す。
//!
//! コマンドの文は場所を調べるのに使うだけで、覚えない。

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::SystemTime;

use memchr::memmem;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;
use serde_json::value::RawValue;
use shoherd_core::{Harness, Millis};

use crate::HarnessHomes;
use crate::discover::entries;
use crate::disk::open_log;
use crate::git::{is_linked_worktree, worktree_of};
use crate::lines::{each_line, read_lines};
use crate::log::parse_time;
use crate::made::Writes;
use crate::tally::{Tally, workers};

/// 裏で動かしたコマンドは終わった時刻が分からないので、これだけ動いていたとみなす。
const BACKGROUND: Millis = 10 * 60_000;
/// これより長く動くものは、開発サーバーのように動かしたままにしたもの。
const LONGEST: Millis = 60 * 60_000;
/// Codex がファイルを書いてから、書いたことを記録するまで。
const BEFORE_CHANGE: Millis = 5_000;

/// 1つのコマンドを動かしていた時間と、場所の1つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    start: Millis,
    /// 動いていた長さ（ミリ秒）。数十万件を覚えるので、終わりの時刻より小さい型にする
    length: u32,
    /// `Scanned::places` の位置
    place: u32,
}

impl Run {
    fn end(self) -> Millis {
        self.start + Millis::from(self.length)
    }
}

/// 結果をまだ読んでいないコマンド。動かしている間に場所ができることがあるので、場所は終わってから調べる。
#[derive(Debug, Clone)]
struct Waiting {
    start: Millis,
    cwd: PathBuf,
    command: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Scanned {
    len: u64,
    modified: Option<SystemTime>,
    next: u64,
    title: Option<String>,
    places: Vec<Arc<Path>>,
    /// `places` の位置
    known: HashMap<Arc<Path>, u32>,
    runs: Vec<Run>,
    waiting: HashMap<String, Waiting>,
    /// ファイルを書くツールが扱ったもの。1つの会話を詳しく見るときだけ集める
    pub writes: Option<Writes>,
}

impl Scanned {
    fn place(&mut self, root: PathBuf) -> u32 {
        if let Some(index) = self.known.get(root.as_path()) {
            return *index;
        }
        let index = u32::try_from(self.places.len()).unwrap_or(u32::MAX);
        let root: Arc<Path> = root.into();
        self.places.push(Arc::clone(&root));
        self.known.insert(root, index);
        index
    }

    /// `start` から `end` まで動いていたコマンド。
    pub fn add(&mut self, start: Millis, end: Millis, places: Vec<PathBuf>) {
        let length = u32::try_from((end - start).clamp(0, LONGEST)).unwrap_or_default();
        for place in places {
            let place = self.place(place);
            self.runs.push(Run {
                start,
                length,
                place,
            });
        }
    }

    /// まだ終わっていないコマンドを、`now` まで動いていたことにしたもの。
    pub fn until(&self, now: Millis, places: &mut Places) -> Self {
        let mut all = self.clone();
        for (_, one) in all.waiting.drain().collect::<Vec<_>>() {
            all.add(one.start, now, places.of(&one.cwd, &one.command));
        }
        all
    }

    pub fn places(&self) -> impl Iterator<Item = &Path> {
        self.places.iter().map(AsRef::as_ref)
    }

    /// 最初のコマンドを始めた時刻。
    pub fn started_at(&self) -> Option<Millis> {
        self.runs.iter().map(|run| run.start).min()
    }
}

/// 全ログから集めた記録。2回目からは、変わったログだけを読む。
#[derive(Debug, Default)]
pub struct CommandStore {
    logs: HashMap<PathBuf, (Harness, Scanned)>,
}

impl CommandStore {
    /// `home` は利用者のホーム。
    pub fn refresh(
        &mut self,
        homes: &HarnessHomes,
        home: &Path,
        harnesses: &[Harness],
        tally: &Tally,
    ) {
        let mut logs = Vec::new();
        for harness in harnesses {
            let names = match harness {
                Harness::ClaudeCode => &["projects"][..],
                Harness::Codex => &["sessions", "archived_sessions"],
                Harness::Agy | Harness::Grok | Harness::OpenCode => &[],
            };
            for folder in names.iter().flat_map(|name| homes.folders(*harness, name)) {
                find_logs(&folder, *harness, &mut logs);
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
        tally.expect(jobs.len());
        let next = AtomicUsize::new(0);
        thread::scope(|scope| {
            for _ in 0..workers() {
                scope.spawn(|| {
                    let mut places = Places::new(home);
                    while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let mut job = job.lock().expect("1つの仕事は1つのスレッドだけが扱う");
                        let (harness, path, scanned) = &mut *job;
                        // 読めないログが1つあっても、残りを続ける。
                        let _ = scan(*harness, path, scanned, &mut places);
                        tally.finish();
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

    /// コマンドを動かした場所。重なりも含む。
    pub(crate) fn places(&self) -> impl Iterator<Item = &Path> {
        let logs = self.logs.values();
        logs.flat_map(|(_, scanned)| scanned.places())
    }

    pub(crate) fn timeline(&self) -> Timeline<'_> {
        Timeline::of(self.logs.values().collect())
    }
}

/// フォルダを作ったと考えられるコマンドの、会話。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Maker<'a> {
    pub harness: Harness,
    pub title: Option<&'a str>,
}

/// 始めた順に並べた、すべてのコマンド。
pub(crate) struct Timeline<'a> {
    runs: Vec<(Run, u32)>,
    /// その位置までで、最も遅く終わった時刻
    latest: Vec<Millis>,
    logs: Vec<&'a (Harness, Scanned)>,
}

impl<'a> Timeline<'a> {
    /// ファイルシステムとログの時刻のずれとして許す長さ。
    pub const SLACK: Millis = 1000;

    pub fn of(logs: Vec<&'a (Harness, Scanned)>) -> Self {
        let mut runs: Vec<(Run, u32)> = Vec::new();
        for (index, (_, scanned)) in logs.iter().enumerate() {
            let log = u32::try_from(index).unwrap_or(u32::MAX);
            runs.extend(scanned.runs.iter().map(|run| (*run, log)));
        }
        runs.sort_unstable_by_key(|(run, _)| run.start);
        let mut last = Millis::MIN;
        let latest = runs.iter().map(|(run, _)| {
            last = last.max(run.end());
            last
        });
        Timeline {
            latest: latest.collect(),
            runs,
            logs,
        }
    }

    /// `born` に動いていて、`path` を含む場所のコマンド。いくつかあれば、場所が最も近いもの。
    pub fn maker(&self, path: &Path, born: Millis) -> Option<Maker<'a>> {
        let after = self
            .runs
            .partition_point(|(run, _)| run.start <= born + Self::SLACK);
        let mut best = None;
        for index in (0..after).rev() {
            if self.latest[index] < born - Self::SLACK {
                break;
            }
            let (run, log) = self.runs[index];
            if run.end() < born - Self::SLACK {
                continue;
            }
            let (harness, scanned) = self.logs[log as usize];
            let place = &scanned.places[run.place as usize];
            if !path.starts_with(place) {
                continue;
            }
            // 場所が同じなら、短いコマンドの方が確からしい。
            let rank = (place.components().count(), Reverse(run.length));
            if best.is_none_or(|(known, _)| rank > known) {
                let title = scanned.title.as_deref();
                let harness = *harness;
                best = Some((rank, Maker { harness, title }));
            }
        }
        best.map(|(_, maker)| maker)
    }
}

/// パスから、調べる場所を決める。同じパスは1度だけ調べる。
pub(crate) struct Places<'a> {
    home: &'a Path,
    known: HashMap<PathBuf, Option<PathBuf>>,
    /// コマンドに書かれたパスは、それを含むリポジトリでなく、そのものだけを場所にする
    is_strict: bool,
}

impl<'a> Places<'a> {
    pub fn new(home: &'a Path) -> Self {
        Self {
            home,
            known: HashMap::new(),
            is_strict: false,
        }
    }

    pub fn strict(home: &'a Path) -> Self {
        Self {
            is_strict: true,
            ..Self::new(home)
        }
    }

    /// コマンドを動かしたフォルダと、コマンドに書かれたパスの場所。
    pub fn of(&mut self, cwd: &Path, command: &str) -> Vec<PathBuf> {
        let is_edge = |letter: char| letter.is_whitespace() || "'\"`;|&()<>=,".contains(letter);
        let home = self.home;
        let written = command.split(is_edge).filter_map(|word| {
            let in_home = word
                .strip_prefix("~/")
                .or_else(|| word.strip_prefix("$HOME/"));
            match in_home {
                Some(rest) => Some(home.join(rest)),
                // 相対パスも、リンクをたどると作業フォルダの外を指すことがある。
                None => (word.contains('/') || word == "..").then(|| cwd.join(word)),
            }
        });
        let mut roots: Vec<PathBuf> = self.root(cwd.to_owned()).into_iter().collect();
        for path in written {
            let root = match self.is_strict {
                true => self.exact(path, cwd),
                false => self.root(path),
            };
            roots.extend(root.filter(|root| !roots.contains(root)));
        }
        roots
    }

    /// 書かれたパスそのもの。
    fn exact(&mut self, path: PathBuf, cwd: &Path) -> Option<PathBuf> {
        let real = path.canonicalize().ok()?;
        // `cd` の後の `../..` は、どこを指すか分からない。作業フォルダの外側は広すぎて、
        // ほかのプログラムが作ったものまで入る。
        if cwd.starts_with(&real) || is_shared(&real, self.home) {
            return None;
        }
        self.root(path)?;
        Some(real)
    }

    /// リポジトリの中なら、その一番上。もう残っていない場所と、調べない場所は `None`
    fn root(&mut self, path: PathBuf) -> Option<PathBuf> {
        if let Some(root) = self.known.get(&path) {
            return root.clone();
        }
        let root = self.find(&path);
        self.known.insert(path, root.clone());
        root
    }

    fn find(&self, path: &Path) -> Option<PathBuf> {
        let real = path.canonicalize().ok()?;
        let dir = if real.is_dir() { &real } else { real.parent()? };
        if self.is_strict && real == *dir && is_shared(dir, self.home) {
            return None;
        }
        if !is_searchable(dir, self.home) {
            // T3 Code などは、作業ツリーを自分のデータのフォルダの中に作る。
            let is_ours = |root: &PathBuf| is_linked_worktree(root) && root.starts_with(self.home);
            let root = worktree_of(dir).filter(|_| self.is_strict)?.root;
            return Some(root)
                .filter(is_ours)
                .filter(|root| !is_protected(root, self.home));
        }
        // ホーム全体を Git で管理していることもある。
        let root = worktree_of(dir).map(|worktree| worktree.root);
        root.filter(|root| is_searchable(root, self.home))
            .or_else(|| Some(dir.to_owned()))
    }
}

/// ほかのプログラムとも共用する、一時フォルダそのものか。
fn is_shared(dir: &Path, home: &Path) -> bool {
    if dir.starts_with(home) {
        return false;
    }
    let is_temporary = ["/tmp", "/private/tmp"].iter().any(|root| dir == *root);
    // macOS は、利用者ごとに `/private/var/folders/xx/yyyy/T` を使う。
    let rest = dir.strip_prefix("/private/var/folders");
    is_temporary || rest.is_ok_and(|rest| rest.components().count() <= 3)
}

/// macOS の書類などのフォルダは、読むだけで OS が許可を求める。
pub(crate) fn is_protected(path: &Path, home: &Path) -> bool {
    const PROTECTED: [&str; 8] = [
        "Library",
        "Applications",
        "Desktop",
        "Documents",
        "Downloads",
        "Movies",
        "Music",
        "Pictures",
    ];
    let first = path
        .strip_prefix(home)
        .ok()
        .and_then(|path| path.iter().next());
    cfg!(target_os = "macos")
        && first.is_some_and(|first| PROTECTED.iter().any(|name| first == *name))
}

/// 中を調べてよい場所か。
///
/// OS、道具、設定の置き場所は、エージェントが作ったものがあっても片付ける対象にしない。
fn is_searchable(dir: &Path, home: &Path) -> bool {
    const TEMPORARY: [&str; 3] = ["/tmp", "/private/tmp", "/private/var/folders"];
    const SYSTEM: [&str; 22] = [
        "/Applications",
        "/Library",
        "/System",
        "/Volumes",
        "/bin",
        "/boot",
        "/cores",
        "/dev",
        "/etc",
        "/lib",
        "/lib64",
        "/nix",
        "/opt",
        "/private",
        "/proc",
        "/root",
        "/run",
        "/sbin",
        "/snap",
        "/sys",
        "/usr",
        "/var",
    ];
    // 一時フォルダの下を仮のホームにするテストでも、ホームの決まりを先に当てはめる。
    if let Ok(inside) = dir.strip_prefix(home) {
        let Some(first) = inside.components().next() else {
            return false;
        };
        let first = first.as_os_str().to_string_lossy();
        return !first.starts_with('.') && !is_protected(dir, home);
    }
    !home.starts_with(dir)
        && (TEMPORARY.iter().any(|root| dir.starts_with(root))
            || !SYSTEM.iter().any(|root| dir.starts_with(root)))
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

pub(crate) fn scan(
    harness: Harness,
    path: &Path,
    scanned: &mut Scanned,
    places: &mut Places,
) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    let (len, modified) = (metadata.len(), metadata.modified().ok());
    if scanned.modified.is_some() && (scanned.len, scanned.modified) == (len, modified) {
        return Ok(());
    }
    let is_zst = path.extension().is_some_and(|kind| kind == "zst");
    if len < scanned.next || is_zst {
        *scanned = Scanned {
            writes: scanned.writes.take().map(|_| Writes::default()),
            ..Scanned::default()
        };
    }

    let finders = Finders::new(harness);
    if is_zst {
        each_line(open_log(path)?, |line| finders.read(line, scanned, places))?;
    } else {
        let start = scanned.next;
        let file = fs::File::open(path)?;
        scanned.next = read_lines(file, start, len, |line| finders.read(line, scanned, places))?;
    }
    scanned.len = len;
    scanned.modified = modified;
    scanned.runs.shrink_to_fit();
    Ok(())
}

/// 必要な行だけを JSON として読むため、先に文字列で絞り込む。
struct Finders {
    harness: Harness,
    command: memmem::Finder<'static>,
    result: memmem::Finder<'static>,
    title: memmem::Finder<'static>,
    write: memmem::Finder<'static>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeLine<'a> {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    cwd: Option<PathBuf>,
    forked_from: Option<IgnoredAny>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    #[serde(borrow)]
    message: Option<ClaudeMessage<'a>>,
    #[serde(borrow)]
    tool_use_result: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct ClaudeMessage<'a> {
    #[serde(borrow)]
    content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct ClaudeBlock {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    name: Option<String>,
    tool_use_id: Option<String>,
    input: Option<ClaudeInput>,
}

#[derive(Deserialize)]
struct ClaudeInput {
    command: Option<Value>,
    file_path: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeResult {
    #[serde(rename = "type")]
    kind: Option<Value>,
    background_task_id: Option<IgnoredAny>,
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
    cwd: Option<PathBuf>,
    #[serde(default)]
    command: Vec<String>,
    duration: Option<CodexDuration>,
    /// パスごとの変更
    #[serde(default)]
    changes: HashMap<PathBuf, Value>,
}

#[derive(Deserialize)]
struct CodexDuration {
    secs: Millis,
}

impl Finders {
    fn new(harness: Harness) -> Self {
        let command = match harness {
            Harness::ClaudeCode => "\"name\":\"Bash\"",
            Harness::Codex | Harness::Agy | Harness::Grok | Harness::OpenCode => {
                "\"CommandExecution\""
            }
        };
        let write = match harness {
            Harness::ClaudeCode => "\"name\":\"Write\"",
            _ => "\"FileChange\"",
        };
        Self {
            harness,
            write: memmem::Finder::new(write),
            command: memmem::Finder::new(command),
            result: memmem::Finder::new("\"tool_use_id\""),
            title: memmem::Finder::new("-title\""),
        }
    }

    fn read(&self, line: &[u8], scanned: &mut Scanned, places: &mut Places) {
        let has = |finder: &memmem::Finder| finder.find(line).is_some();
        let writes = scanned.writes.as_ref();
        let is_writing = writes.is_some_and(Writes::is_waiting);
        let has_write = writes.is_some() && has(&self.write);
        match self.harness {
            Harness::ClaudeCode => {
                let is_result = (is_writing || !scanned.waiting.is_empty()) && has(&self.result);
                if is_result || has_write || has(&self.command) || has(&self.title) {
                    read_claude(line, scanned, places);
                }
            }
            Harness::Codex if has_write || has(&self.command) => read_codex(line, scanned, places),
            _ => {}
        }
    }
}

fn read_claude(line: &[u8], scanned: &mut Scanned, places: &mut Places) {
    let Ok(line) = serde_json::from_slice::<ClaudeLine>(line) else {
        return;
    };
    match line.kind.as_deref() {
        // 利用者が付けた題を、自動の題より優先する。
        Some("custom-title") => scanned.title = line.custom_title,
        Some("ai-title") if scanned.title.is_none() => scanned.title = line.ai_title,
        _ => {}
    }
    // 分岐したときに、元の会話から写された行。
    if line.forked_from.is_some() && scanned.writes.is_some() {
        return;
    }
    let blocks = line
        .message
        .and_then(|message| message.content)
        .and_then(|raw| serde_json::from_str::<Vec<ClaudeBlock>>(raw.get()).ok());
    let (Some(blocks), Some(at)) = (blocks, line.timestamp.as_deref().and_then(parse_time)) else {
        return;
    };
    for block in blocks {
        match (block.kind.as_str(), block.id, block.tool_use_id) {
            ("tool_use", Some(id), _) if block.name.as_deref() == Some("Bash") => {
                let command = block.input.and_then(|input| input.command);
                let command = command.as_ref().and_then(Value::as_str).unwrap_or_default();
                let waiting = Waiting {
                    start: at,
                    cwd: line.cwd.clone().unwrap_or_else(|| PathBuf::from("/")),
                    command: command.to_owned(),
                };
                scanned.waiting.insert(id, waiting);
            }
            ("tool_use", Some(id), _) if block.name.as_deref() == Some("Write") => {
                let path = block.input.and_then(|input| input.file_path);
                let path = path.as_ref().and_then(Value::as_str);
                if let Some((writes, path)) = scanned.writes.as_mut().zip(path) {
                    writes.open(&id, at, path);
                }
            }
            ("tool_result", _, Some(id)) => {
                let result = line
                    .tool_use_result
                    .and_then(|raw| serde_json::from_str::<ClaudeResult>(raw.get()).ok());
                if let Some(writes) = &mut scanned.writes {
                    // 前からあったファイルの上書き。
                    let is_update = |result: &ClaudeResult| {
                        result.kind.as_ref().is_some_and(|kind| kind == "update")
                    };
                    if result.as_ref().is_some_and(is_update) {
                        writes.cancel(&id);
                    }
                    writes.close(&id, at);
                }
                if let Some(ran) = scanned.waiting.remove(&id) {
                    let continues =
                        result.is_some_and(|result| result.background_task_id.is_some());
                    let end = if continues { at + BACKGROUND } else { at };
                    scanned.add(ran.start, end, places.of(&ran.cwd, &ran.command));
                }
            }
            _ => {}
        }
    }
}

fn read_codex(line: &[u8], scanned: &mut Scanned, places: &mut Places) {
    let Ok(line) = serde_json::from_slice::<CodexLine>(line) else {
        return;
    };
    let (Some(item), Some(at)) = (
        line.payload.item,
        line.timestamp.as_deref().and_then(parse_time),
    ) else {
        return;
    };
    if let Some(writes) = &mut scanned.writes
        && item.kind == "FileChange"
    {
        let added = item.changes.iter().filter(|(_, how)| how["type"] == "add");
        for (path, _) in added {
            let id = path.to_string_lossy();
            writes.open(&id, at - BEFORE_CHANGE, path);
            writes.close(&id, at);
        }
    }
    if item.kind != "CommandExecution" {
        return;
    }
    // 残るのは終わった時刻と、かかった時間。
    let length = item.duration.map_or(0, |duration| duration.secs + 1) * 1000;
    let roots = places.of(
        item.cwd.as_deref().unwrap_or(Path::new("/")),
        &item.command.join(" "),
    );
    scanned.add(at - length.min(LONGEST), at, roots);
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use ruzstd::encoding::{CompressionLevel, compress_to_vec};
    use serde_json::{Value, json};

    use super::*;

    const NOON: Millis = 1_796_115_600_000;
    const SECOND: Millis = 1000;

    struct Logs {
        home: PathBuf,
        homes: HarnessHomes,
        store: CommandStore,
        _dir: tempfile::TempDir,
    }

    impl Logs {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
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
            for name in ["work/app/.git", "work/app/src", "work/other"] {
                fs::create_dir_all(home.join(name)).unwrap();
            }
            Self {
                home,
                homes,
                store: CommandStore::default(),
                _dir: dir,
            }
        }

        fn append(&self, name: &str, lines: &[Value]) {
            let path = self.home.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            for line in lines {
                writeln!(file, "{line}").unwrap();
            }
        }

        /// `born` に `path` を作ったコマンドの作業名。
        fn maker(&mut self, path: &str, born: Millis) -> Option<(Harness, Option<String>)> {
            let all = [Harness::ClaudeCode, Harness::Codex];
            self.store
                .refresh(&self.homes, &self.home, &all, &Tally::new(&|_| {}));
            let timeline = self.store.timeline();
            let maker = timeline.maker(&self.home.join(path), born)?;
            Some((maker.harness, maker.title.map(str::to_owned)))
        }
    }

    fn time(at: Millis) -> String {
        let time = jiff::Timestamp::from_millisecond(at).unwrap();
        time.to_string()
    }

    fn start(id: &str, at: Millis, cwd: &Path, command: &str) -> Value {
        json!({"type": "assistant", "timestamp": time(at), "cwd": cwd, "message": {"content": [
            {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}})
    }

    fn end(id: &str, at: Millis, result: &Value) -> Value {
        json!({"type": "user", "timestamp": time(at), "toolUseResult": result, "message": {"content": [
            {"type": "tool_result", "tool_use_id": id, "content": ""}]}})
    }

    #[test]
    fn a_folder_belongs_to_the_command_that_was_running() {
        let mut logs = Logs::new();
        let app = logs.home.join("work/app/src");
        let log = ".claude/projects/app/s.jsonl";
        logs.append(log, &[start("a", NOON, &app, "make")]);
        // まだ終わっていないコマンドは、いつまで動いていたか分からない。
        assert_eq!(logs.maker("work/app/out", NOON), None);

        logs.append(
            log,
            &[
                end("a", NOON + 60 * SECOND, &json!({"stdout": ""})),
                json!({"type": "ai-title", "aiTitle": "自動の題"}),
            ],
        );
        let mine = |title: &str| Some((Harness::ClaudeCode, Some(title.to_owned())));
        let at = NOON + 30 * SECOND;
        assert_eq!(logs.maker("work/app/out", at), mine("自動の題"));
        assert_eq!(logs.maker("work/other/out", at), None);
        assert_eq!(logs.maker("work/app/out", NOON + 90 * SECOND), None);
        assert_eq!(logs.maker("work/app/out", NOON - 90 * SECOND), None);

        // 裏で動かしたコマンドは、結果が返った後も動いている。
        let later = NOON + 600 * SECOND;
        logs.append(
            log,
            &[
                json!({"type": "custom-title", "customTitle": "付けた題"}),
                start("b", later, &app, "make watch"),
                end("b", later, &json!({"backgroundTaskId": "x"})),
            ],
        );
        let born = later + 120 * SECOND;
        assert_eq!(logs.maker("work/app/out", born), mine("付けた題"));
    }

    #[test]
    fn compressed_codex_logs_are_read_too() {
        let mut logs = Logs::new();
        let line = json!({"timestamp": time(NOON), "payload": {"item": {
            "type": "CommandExecution", "cwd": logs.home.join("work/app"),
            "command": ["bash", "-lc", "npm ci"], "duration": {"secs": 20, "nanos": 5}}}});
        let file = logs.home.join(".codex/sessions/2026/12/01/r.jsonl.zst");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            &file,
            compress_to_vec(format!("{line}\n").as_bytes(), CompressionLevel::Fastest),
        )
        .unwrap();

        let path = "work/app/node_modules";
        let codex = Some((Harness::Codex, None));
        assert_eq!(logs.maker(path, NOON - 10 * SECOND), codex);
        assert_eq!(logs.maker(path, NOON - 60 * SECOND), None);
    }

    #[test]
    fn the_closest_place_wins() {
        let mut logs = Logs::new();
        let work = logs.home.join("work");
        for (name, cwd) in [("outer", work.clone()), ("inner", work.join("app"))] {
            let log = format!(".claude/projects/{name}/s.jsonl");
            let title = json!({"type": "ai-title", "aiTitle": name});
            let done = end("a", NOON + 9 * SECOND, &json!({}));
            logs.append(&log, &[title, start("a", NOON, &cwd, "make"), done]);
        }
        let title = |found: Option<(Harness, Option<String>)>| found.unwrap().1.unwrap();
        assert_eq!(title(logs.maker("work/app/out", NOON)), "inner");
        assert_eq!(title(logs.maker("work/other/out", NOON)), "outer");
    }

    #[test]
    fn places_written_in_a_command_are_found() {
        let logs = Logs::new();
        let home = &logs.home;
        let mut places = Places::new(home);
        let (app, other) = (home.join("work/app"), home.join("work/other"));
        let mut of = |cwd: &Path, command: &str| places.of(cwd, command);
        assert_eq!(of(&app.join("src"), "ls"), std::slice::from_ref(&app));
        let both = [app.clone(), other.clone()];
        assert_eq!(of(&app, "cd ~/work/other && make"), both);
        assert_eq!(of(&app, "cp a \"$HOME/work/other/\""), both);
        assert_eq!(of(&app, "make -C ../other"), both);
        assert_eq!(of(&app, "make -C ../gone"), std::slice::from_ref(&app));
        // ホームそのものや、設定のフォルダは調べない。
        assert_eq!(of(home, "ls ~/.claude/"), Vec::<PathBuf>::new());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, app.join("link")).unwrap();
            assert_eq!(of(&app, "make -C link/"), both);
        }
    }

    #[test]
    fn system_and_protected_folders_are_not_searched() {
        let home = Path::new("/home/me");
        let is = |path: &str| is_searchable(Path::new(path), home);
        for path in ["/home/me/work", "/tmp/a", "/private/tmp/a", "/work"] {
            assert!(is(path), "{path}");
        }
        for path in ["/", "/home", "/home/me", "/home/me/.config/a", "/usr/lib"] {
            assert!(!is(path), "{path}");
        }
        assert_eq!(is("/home/me/Documents/a"), !cfg!(target_os = "macos"));
    }
}
