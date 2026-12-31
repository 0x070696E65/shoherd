//! エージェントメモリ、会話履歴、データベースの場所と容量。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, DirEntry, File, Metadata};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};

use rayon::prelude::*;
use ruzstd::decoding::StreamingDecoder;
use serde::Deserialize;
use shoherd_core::{Author, Harness, Millis};

use crate::codex::conversation_in;
use crate::context::read_remarks;
use crate::discover::{entries, to_millis};
use crate::log::read_facts;
use crate::tally::crew;
use crate::{HarnessHomes, agy, grok, opencode};

/// 作業ディレクトリを探すために読む、ログの先頭の長さ。
const HEAD: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Size {
    pub bytes: u64,
    /// ディスク上で実際に使っている量
    pub allocated: u64,
    pub files: usize,
    pub modified_at: Millis,
}

impl Size {
    pub(crate) fn add(&mut self, metadata: &Metadata) {
        self.bytes += metadata.len();
        self.allocated += allocated(metadata);
        self.files += 1;
        let modified_at = to_millis(metadata.modified()).unwrap_or_default();
        self.modified_at = self.modified_at.max(modified_at);
    }

    fn plus(self, other: Self) -> Self {
        Self {
            bytes: self.bytes + other.bytes,
            allocated: self.allocated + other.allocated,
            files: self.files + other.files,
            modified_at: self.modified_at.max(other.modified_at),
        }
    }
}

#[cfg(unix)]
fn allocated(metadata: &Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    metadata.blocks() * 512
}

#[cfg(not(unix))]
fn allocated(metadata: &Metadata) -> u64 {
    metadata.len()
}

/// ファイルか、フォルダの中の全ファイルの合計。シンボリックリンクはたどらない。
pub fn size_of(path: &Path) -> Size {
    size_without(path, &[])
}

/// `skip` のフォルダの中を除いた合計。
pub(crate) fn size_without(path: &Path, skip: &[PathBuf]) -> Size {
    let mut size = Size::default();
    walk(path, skip, &mut |_, metadata| size.add(metadata));
    size
}

/// フォルダを移すと空く量。同じ実体を指すファイル（ハードリンク）は、1回だけ数える。
///
/// Rust のビルド結果などでは、同じ実体が何度も出てくる。
///
/// 数十万のファイルが入っていることがあるので、`crew` の中で呼び、手分けして調べる。
pub(crate) fn usage_of(folder: &Path) -> Size {
    usage_in(folder, &Mutex::default())
}

/// `seen` は、もう数えたハードリンク。
fn usage_in(folder: &Path, seen: &Mutex<HashSet<u64>>) -> Size {
    // 調べている間に消えたものと、読めないものは数えない。
    let entries: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    // 1つのフォルダに10万個のファイルが並ぶこともある。
    let sizes = entries.par_iter().map(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => usage_in(&entry.path(), seen),
        Ok(kind) if kind.is_file() => file_usage(entry, seen),
        _ => Size::default(),
    });
    sizes.reduce(Size::default, Size::plus)
}

fn file_usage(file: &DirEntry, seen: &Mutex<HashSet<u64>>) -> Size {
    let mut size = Size::default();
    if let Ok(metadata) = file.metadata()
        && (links(&metadata) < 2
            || seen
                .lock()
                .is_ok_and(|mut seen| seen.insert(inode(&metadata))))
    {
        size.add(&metadata);
    }
    size
}

/// フォルダの直下にある1つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    pub name: String,
    pub is_folder: bool,
    pub size: Size,
}

/// `folder` の直下にあるもの。フォルダは、中の全部を合わせた大きさにする。リンクはたどらない。
pub fn children_of(folder: &Path) -> io::Result<Vec<Child>> {
    let entries: Vec<_> = fs::read_dir(folder)?.flatten().collect();
    let child = |entry: &DirEntry| {
        let metadata = entry.metadata().ok()?;
        let is_folder = metadata.is_dir();
        let mut size = Size::default();
        if is_folder {
            size = usage_of(&entry.path());
        } else {
            size.add(&metadata);
        }
        Some(Child {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_folder,
            size,
        })
    };
    Ok(crew().install(|| entries.par_iter().filter_map(child).collect()))
}

fn size_of_all(paths: &[PathBuf]) -> Size {
    let sizes = paths.iter().map(|path| size_of(path));
    sizes.fold(Size::default(), Size::plus)
}

/// 確認した後に変わっていないかを調べるための、ファイルの特徴。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    modified: Option<std::time::SystemTime>,
    inode: u64,
}

pub type Stamps = BTreeMap<PathBuf, FileStamp>;

/// `paths` とその中の全ファイルの特徴。読めないものがあれば失敗にする。
pub fn stamps_of(paths: &[PathBuf]) -> io::Result<Stamps> {
    let mut stamps = Stamps::new();
    for path in paths {
        collect_stamps(path, &mut stamps)?;
    }
    Ok(stamps)
}

/// 会話の特徴。OpenCode の会話にはファイルがないので、DB の中の量と更新時刻にする。
pub fn conversation_stamps(conversation: &Conversation) -> io::Result<Stamps> {
    if conversation.harness != Harness::OpenCode {
        return stamps_of(&conversation.paths);
    }
    let db = opencode::database(&conversation.root);
    let mut stored = opencode::stored(&db)?;
    let found = with_children(Harness::OpenCode, &conversation.root, stored.clone());
    let mut found = found.into_iter().map(|one| one.conversation);
    let found = found.find(|one| one.session_id == conversation.session_id);
    let found = found.ok_or(io::ErrorKind::NotFound)?;
    stored.retain(|one| one.id == found.session_id || found.children.contains(&one.id));
    let stamps = stored.into_iter().map(|one| {
        let changed = Duration::from_millis(u64::try_from(one.size.modified_at).unwrap_or(0));
        let stamp = FileStamp {
            len: one.size.bytes,
            modified: Some(UNIX_EPOCH + changed),
            inode: 0,
        };
        (db.join(one.id), stamp)
    });
    Ok(stamps.collect())
}

/// フォルダ全体を1つにまとめた特徴。中のファイルが数十万になるものは、1つずつ覚えない。
pub fn folder_stamp(path: &Path) -> io::Result<Stamps> {
    let metadata = fs::symlink_metadata(path)?;
    let size = crew().install(|| usage_of(path));
    let changed = Duration::from_millis(u64::try_from(size.modified_at).unwrap_or_default());
    let stamp = FileStamp {
        len: size.allocated,
        modified: Some(UNIX_EPOCH + changed),
        inode: inode(&metadata),
    };
    Ok(Stamps::from([(path.to_owned(), stamp)]))
}

fn collect_stamps(path: &Path, stamps: &mut Stamps) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            collect_stamps(&entry?.path(), stamps)?;
        }
        return Ok(());
    }
    let stamp = FileStamp {
        len: metadata.len(),
        modified: metadata.modified().ok(),
        inode: inode(&metadata),
    };
    stamps.insert(path.to_owned(), stamp);
    Ok(())
}

#[cfg(unix)]
fn inode(metadata: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(metadata)
}

#[cfg(not(unix))]
fn inode(_: &Metadata) -> u64 {
    0
}

#[cfg(unix)]
fn links(metadata: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::nlink(metadata)
}

#[cfg(not(unix))]
fn links(_: &Metadata) -> u64 {
    1
}

fn walk(path: &Path, skip: &[PathBuf], each: &mut impl FnMut(&Path, &Metadata)) {
    // 調べている間に消えたものと、読めないものは数えない。
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if metadata.is_dir() {
        if skip.iter().any(|folder| folder == path) {
            return;
        }
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            walk(&entry.path(), skip, each);
        }
    } else if metadata.is_file() {
        each(path, &metadata);
    }
}

/// 空き容量と全体の容量。
#[cfg(unix)]
pub fn free_space(path: &Path) -> Option<(u64, u64)> {
    let stat = rustix::fs::statvfs(path).ok()?;
    Some((stat.f_bavail * stat.f_frsize, stat.f_blocks * stat.f_frsize))
}

#[cfg(not(unix))]
pub fn free_space(_: &Path) -> Option<(u64, u64)> {
    None
}

/// エージェントメモリのフォルダ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    pub harness: Harness,
    /// 対象のディレクトリ。全体で共通のものと、分からないものは `None`
    pub cwd: Option<PathBuf>,
    /// すべてのディレクトリで共通か
    pub is_shared: bool,
    pub location: PathBuf,
    /// `location` は、必ずこの中にある
    pub root: PathBuf,
    /// `location` からの場所と容量。フォルダは `/` で終わり、中の合計を持つ
    pub parts: Vec<(String, Size)>,
}

/// 1つの会話。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub harness: Harness,
    pub session_id: String,
    /// 一緒に移す、サブエージェントの会話の ID
    pub children: Vec<String>,
    pub name: String,
    /// 会話の一覧に書かれた題名。Claude Code と Codex では、ここにはない
    pub title: Option<String>,
    /// 会話ログと、同じ名前のフォルダ。OpenCode では空
    pub paths: Vec<PathBuf>,
    /// `paths` は、必ずこの中にある
    pub root: PathBuf,
    pub size: Size,
}

impl Conversation {
    /// `read_remarks` と `read_context` に渡す場所。
    pub fn log(&self) -> Option<PathBuf> {
        match self.harness {
            Harness::ClaudeCode | Harness::Codex => self.paths.first().cloned(),
            Harness::Agy => Some(agy::transcript(&self.root, &self.session_id)),
            Harness::Grok => Some(self.paths.first()?.join(grok::EVENTS)),
            Harness::OpenCode => Some(opencode::database(&self.root).join(&self.session_id)),
        }
    }

    /// 会話の題名か、なければ最初の指示。
    ///
    /// 会話ログを読むので、`conversations` では求めない。
    pub fn heading(&self) -> Option<String> {
        if self.title.is_some() {
            return self.title.clone();
        }
        let log = self.log()?;
        if matches!(self.harness, Harness::Grok | Harness::OpenCode) {
            let remarks = read_remarks(self.harness, &log).ok()?;
            let mut own = remarks.into_iter().filter(|one| one.author == Author::User);
            return own.next().map(|one| one.text);
        }
        let facts = read_facts(self.harness, &log).ok()?;
        let heading = facts.title.or(facts.first_prompt);
        heading.filter(|text| !text.trim().is_empty())
    }
}

/// agy、Grok、OpenCode が保存している、1つの会話。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Stored {
    pub id: String,
    pub cwd: Option<PathBuf>,
    /// プロジェクトを選ばずに始めた
    pub has_no_project: bool,
    /// 親の会話の ID
    pub parent: Option<String>,
    pub title: Option<String>,
    pub paths: Vec<PathBuf>,
    /// `paths` のほかに使っている量
    pub size: Size,
}

/// サブエージェントの会話を、始めた会話にまとめる。親が残っていないものは、1つの会話とする。
fn with_children(harness: Harness, root: &Path, stored: Vec<Stored>) -> Vec<ConversationIn> {
    let parents: HashMap<_, _> = stored
        .iter()
        .map(|one| (one.id.clone(), one.parent.clone()))
        .collect();
    let top_of = |id: &str| {
        let mut top = id;
        for _ in 0..parents.len() {
            match parents.get(top).and_then(Option::as_deref) {
                Some(parent) if parents.contains_key(parent) => top = parent,
                _ => return top.to_owned(),
            }
        }
        // 壊れた記録で、親が輪になっている。
        id.to_owned()
    };
    let mut families: BTreeMap<String, Vec<Stored>> = BTreeMap::new();
    for one in stored {
        families.entry(top_of(&one.id)).or_default().push(one);
    }
    let families = families.into_iter().map(|(session_id, mut members)| {
        // 先頭のファイルを会話の名前に使う。フォルダを読む順番は OS によって違う。
        members.sort_by_cached_key(|one| (one.id != session_id, one.id.clone()));
        let is_top = |one: &&Stored| one.id == session_id;
        let top = members.iter().find(is_top);
        let cwd = top.and_then(|top| top.cwd.clone());
        let has_no_project = top.is_some_and(|top| top.has_no_project);
        let title = top.and_then(|top| top.title.clone());
        let inner = members.iter().map(|one| one.size);
        let inner = inner.fold(Size::default(), Size::plus);
        let children = members.iter().map(|one| one.id.clone());
        let children = children.filter(|id| *id != session_id).collect();
        let paths: Vec<_> = members.into_iter().flat_map(|one| one.paths).collect();
        let conversation = Conversation {
            harness,
            name: session_id.clone(),
            session_id,
            children,
            title,
            size: size_of_all(&paths).plus(inner),
            paths,
            root: root.to_owned(),
        };
        ConversationIn {
            cwd,
            has_no_project,
            conversation,
        }
    });
    families.collect()
}

/// 会話と、その作業ディレクトリ。
struct ConversationIn {
    cwd: Option<PathBuf>,
    has_no_project: bool,
    conversation: Conversation,
}

/// 作業ディレクトリごとの会話履歴。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationGroup {
    pub harness: Harness,
    pub key: String,
    pub cwd: Option<PathBuf>,
    /// プロジェクトを選ばずに始めた会話か。`cwd` が `None` でも、読めなかったのではない
    pub has_no_project: bool,
    pub location: PathBuf,
    pub conversations: Vec<Conversation>,
}

/// 会話の作業ディレクトリは変わらないので、一度調べたら覚えておく。
#[derive(Debug, Default)]
pub struct DiskScanner {
    cwds: HashMap<PathBuf, Option<PathBuf>>,
}

impl DiskScanner {
    pub fn memories(&mut self, homes: &HarnessHomes) -> Vec<Memory> {
        let mut found = Vec::new();
        let projects = homes.folders(Harness::ClaudeCode, "projects");
        for (project, _) in projects.iter().flat_map(|folder| entries(folder, true)) {
            let location = project.join("memory");
            let parts = parts_of(&location);
            if !parts.is_empty() {
                found.push(Memory {
                    harness: Harness::ClaudeCode,
                    cwd: self.claude_cwd(&project),
                    is_shared: false,
                    location,
                    root: project,
                    parts,
                });
            }
        }
        let folders = ["memories", "memories_v2"].map(|name| homes.folders(Harness::Codex, name));
        for location in folders.into_iter().flatten() {
            let parts = parts_of(&location);
            if !parts.is_empty() {
                found.push(Memory {
                    harness: Harness::Codex,
                    cwd: None,
                    is_shared: true,
                    root: homes.holding(Harness::Codex, &location).to_owned(),
                    location,
                    parts,
                });
            }
        }
        found.extend(grok::memories(&homes.grok));
        found.extend(opencode::memory(&homes.opencode));
        found
    }

    pub fn conversations(&mut self, homes: &HarnessHomes) -> Vec<ConversationGroup> {
        let mut groups = Vec::new();
        let projects = homes.folders(Harness::ClaudeCode, "projects");
        let projects = projects.iter().flat_map(|root| {
            let projects = entries(root, true);
            projects.map(move |(project, _)| (root, project))
        });
        for (root, project) in projects {
            let conversations: Vec<_> = entries(&project, false)
                .filter(|(path, _)| path.extension().is_some_and(|kind| kind == "jsonl"))
                .filter_map(|(path, _)| claude_conversation(root, path))
                .collect();
            if !conversations.is_empty() {
                let is_main = homes.holding(Harness::ClaudeCode, root) == homes.claude;
                groups.push(ConversationGroup {
                    harness: Harness::ClaudeCode,
                    // 同じディレクトリの会話が、別のアカウントにもあることがある。
                    key: if is_main {
                        name_of(&project)
                    } else {
                        project.display().to_string()
                    },
                    cwd: self.claude_cwd(&project),
                    has_no_project: false,
                    location: project,
                    conversations,
                });
            }
        }

        // 保存先を写して分けたアカウントには、同じ名前の会話があるので、まとめない。
        let mut codex: BTreeMap<(PathBuf, Option<PathBuf>), Vec<Conversation>> = BTreeMap::new();
        for root in ["sessions", "archived_sessions"] {
            for folder in homes.folders(Harness::Codex, root) {
                let home = homes.holding(Harness::Codex, &folder);
                walk(&folder, &[], &mut |path, metadata| {
                    if let Some(conversation) = codex_conversation(home, &folder, path, metadata) {
                        let key = (home.to_owned(), self.cwd(path, codex_cwd));
                        codex.entry(key).or_default().push(conversation);
                    }
                });
            }
        }
        groups.extend(codex.into_iter().map(|((home, cwd), conversations)| {
            let key = key_of(cwd.as_deref());
            let is_main = home == homes.codex;
            ConversationGroup {
                harness: Harness::Codex,
                key: if is_main {
                    key
                } else {
                    format!("{}:{key}", home.display())
                },
                cwd,
                has_no_project: false,
                location: home.join("sessions"),
                conversations,
            }
        }));
        groups.extend(agy_groups(homes));
        groups.extend(grok_groups(homes));
        groups.extend(opencode_groups(homes));
        groups
    }

    /// 保存先の名前からは元のパスを戻せないので、ログに記録された場所を使う。
    fn claude_cwd(&mut self, project: &Path) -> Option<PathBuf> {
        self.cwd(project, |project| {
            entries(project, false)
                .filter(|(path, _)| path.extension().is_some_and(|kind| kind == "jsonl"))
                .find_map(|(path, _)| claude_cwd(&path))
        })
    }

    fn cwd(&mut self, key: &Path, find: impl Fn(&Path) -> Option<PathBuf>) -> Option<PathBuf> {
        if let Some(known) = self.cwds.get(key) {
            return known.clone();
        }
        let cwd = find(key);
        self.cwds.insert(key.to_owned(), cwd.clone());
        cwd
    }
}

/// CLI、アプリ、T3 Code のどれで動かしたものも、同じディレクトリなら1つにまとめる。
fn agy_groups(homes: &HarnessHomes) -> Vec<ConversationGroup> {
    let mut groups: BTreeMap<_, Vec<Conversation>> = BTreeMap::new();
    for folder in agy::folders(homes) {
        for mut one in with_children(Harness::Agy, &folder, agy::stored(&folder)) {
            // どのアプリの会話か分かるよう、ID でなくファイルの場所で示す。
            if let Some(path) = one.conversation.paths.first() {
                one.conversation.name = path.display().to_string();
            }
            let place = (one.cwd, one.has_no_project);
            groups.entry(place).or_default().push(one.conversation);
        }
    }
    let groups = groups
        .into_iter()
        .map(|((cwd, has_no_project), conversations)| {
            // 1つしか開けないので、いちばん大きい会話のある場所にする。
            let largest = conversations.iter().max_by_key(|one| one.size.bytes);
            let location = largest.map(|one| one.root.clone());
            ConversationGroup {
                harness: Harness::Agy,
                key: if has_no_project {
                    agy::NO_PROJECT.to_owned()
                } else {
                    key_of(cwd.as_deref())
                },
                cwd,
                has_no_project,
                location: location.unwrap_or_default(),
                conversations,
            }
        });
    groups.collect()
}

fn grok_groups(homes: &HarnessHomes) -> Vec<ConversationGroup> {
    let folders = entries(&homes.grok.join("sessions"), true);
    let groups = folders.map(|(folder, _)| {
        let found = with_children(Harness::Grok, &folder, grok::stored(&folder));
        let cwd = found.iter().find_map(|one| one.cwd.clone());
        ConversationGroup {
            harness: Harness::Grok,
            key: name_of(&folder),
            cwd,
            has_no_project: false,
            location: folder,
            conversations: found.into_iter().map(|one| one.conversation).collect(),
        }
    });
    groups
        .filter(|group| !group.conversations.is_empty())
        .collect()
}

/// 会話ごとのファイルがないので、容量は DB の中で会話が使っている量にする。
fn opencode_groups(homes: &HarnessHomes) -> Vec<ConversationGroup> {
    let db = opencode::database(&homes.opencode);
    // 知らない形の DB なら、会話がないものとする。
    let stored = opencode::stored(&db).unwrap_or_default();
    let mut groups: BTreeMap<_, Vec<Conversation>> = BTreeMap::new();
    for one in with_children(Harness::OpenCode, &homes.opencode, stored) {
        groups.entry(one.cwd).or_default().push(one.conversation);
    }
    let groups = groups
        .into_iter()
        .map(|(cwd, conversations)| ConversationGroup {
            harness: Harness::OpenCode,
            key: key_of(cwd.as_deref()),
            cwd,
            has_no_project: false,
            location: db.clone(),
            conversations,
        });
    groups.collect()
}

fn key_of(cwd: Option<&Path>) -> String {
    cwd.map_or_else(String::new, |cwd| cwd.display().to_string())
}

/// 会話履歴とエージェントメモリの画面で数える、agy、Grok、OpenCode のフォルダ。
pub(crate) fn folders_in_other_views(homes: &HarnessHomes) -> Vec<PathBuf> {
    let agy = agy::folders(homes).into_iter();
    let agy = agy.flat_map(|folder| agy::PLACES.map(|place| folder.join(place)));
    let grok = entries(&homes.grok.join("sessions"), true).map(|(folder, _)| folder);
    let memories = grok::memories(&homes.grok).into_iter();
    let memories = memories.chain(opencode::memory(&homes.opencode));
    let memories = memories.map(|memory| memory.location);
    agy.chain(grok).chain(memories).collect()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// フォルダの中の、すべてのファイル。名前は `dir` からの場所にする。
pub(crate) fn files_in(dir: &Path) -> Vec<(String, Size)> {
    let mut files = Vec::new();
    walk(dir, &[], &mut |path, metadata| {
        let mut size = Size::default();
        size.add(metadata);
        if let Ok(name) = path.strip_prefix(dir) {
            files.push((name.display().to_string(), size));
        }
    });
    files
}

pub(crate) fn parts_of(dir: &Path) -> Vec<(String, Size)> {
    // リンクになっているフォルダは、保存先の外を指しているかもしれない。
    if !fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.is_dir()) {
        return Vec::new();
    }
    let files = entries(dir, false).map(|(path, _)| (name_of(&path), size_of(&path)));
    let folders = entries(dir, true).map(|(path, _)| (name_of(&path) + "/", size_of(&path)));
    files
        .chain(folders)
        .filter(|(_, size)| size.files > 0)
        .collect()
}

/// 会話ログ1つから、一緒に移すものをまとめる。
pub fn conversation_at(homes: &HarnessHomes, harness: Harness, log: &Path) -> Option<Conversation> {
    let (folder, id, stored) = match harness {
        Harness::ClaudeCode => {
            let root = homes.holding(harness, log).join("projects");
            return claude_conversation(&root, log.to_owned());
        }
        Harness::Codex => {
            let metadata = fs::symlink_metadata(log).ok()?;
            let home = homes.holding(harness, log);
            return codex_conversation(home, home, log, &metadata);
        }
        Harness::Agy => {
            let folder = agy::folder_of(log)?;
            (folder, agy::conversation_of(log)?.1, agy::stored(folder))
        }
        Harness::Grok => {
            let folder = log.ancestors().nth(2)?;
            (folder, grok::conversation_id(log)?, grok::stored(folder))
        }
        Harness::OpenCode => {
            let (db, id) = opencode::split(log)?;
            (db.parent()?, id, opencode::stored(db).ok()?)
        }
    };
    let mut found = with_children(harness, folder, stored).into_iter();
    let found = found.find(|one| one.conversation.session_id == id)?;
    Some(found.conversation)
}

fn claude_conversation(root: &Path, path: PathBuf) -> Option<Conversation> {
    let session_id = path.file_stem()?.to_str()?.to_owned();
    let folder = path.with_extension("");
    let mut size = size_of(&path);
    let name = name_of(&path);
    let mut paths = vec![path];
    if fs::symlink_metadata(&folder).is_ok_and(|metadata| metadata.is_dir()) {
        let extra = size_of(&folder);
        size.bytes += extra.bytes;
        size.files += extra.files;
        size.modified_at = size.modified_at.max(extra.modified_at);
        paths.push(folder);
    }
    Some(Conversation {
        harness: Harness::ClaudeCode,
        session_id,
        children: Vec::new(),
        name,
        title: None,
        paths,
        root: root.to_owned(),
        size,
    })
}

fn codex_conversation(
    home: &Path,
    folder: &Path,
    path: &Path,
    metadata: &Metadata,
) -> Option<Conversation> {
    let session_id = conversation_in(&name_of(path))?.to_owned();
    let mut size = Size::default();
    size.add(metadata);
    Some(Conversation {
        harness: Harness::Codex,
        session_id,
        children: Vec::new(),
        name: path.strip_prefix(folder).ok()?.display().to_string(),
        title: None,
        paths: vec![path.to_owned()],
        root: home.to_owned(),
        size,
    })
}

fn claude_cwd(log: &Path) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Line {
        cwd: Option<PathBuf>,
    }
    let mut reader = BufReader::new(File::open(log).ok()?.take(HEAD));
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).ok()? > 0 {
        if let Ok(Line { cwd: Some(cwd) }) = serde_json::from_slice(&line) {
            return Some(cwd);
        }
        line.clear();
    }
    None
}

fn codex_cwd(log: &Path) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Line {
        payload: Payload,
    }
    #[derive(Deserialize)]
    struct Payload {
        cwd: Option<PathBuf>,
    }
    let mut line = Vec::new();
    open_log(log)
        .ok()?
        .take(HEAD)
        .read_until(b'\n', &mut line)
        .ok()?;
    serde_json::from_slice::<Line>(&line).ok()?.payload.cwd
}

/// 会話ログを先頭から読む。`.zst` は展開しながら読む。
pub(crate) fn open_log(path: &Path) -> io::Result<Box<dyn BufRead>> {
    let file = BufReader::with_capacity(256 * 1024, File::open(path)?);
    if path.extension().is_none_or(|kind| kind != "zst") {
        return Ok(Box::new(file));
    }
    let decoder = StreamingDecoder::new(file).map_err(io::Error::other)?;
    Ok(Box::new(BufReader::with_capacity(256 * 1024, decoder)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

    pub const ID: &str = "00000000-0000-0000-0000-000000000001";

    pub fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if path.extension().is_some_and(|kind| kind == "zst") {
            fs::write(
                path,
                compress_to_vec(text.as_bytes(), CompressionLevel::Fastest),
            )
            .unwrap();
        } else {
            fs::write(path, text).unwrap();
        }
    }

    pub fn homes(dir: &Path) -> HarnessHomes {
        HarnessHomes {
            claude: dir.join("claude"),
            codex: dir.join("codex"),
            t3: vec![dir.join("t3")],
            orca: Vec::new(),
            cmux: dir.join("cmux"),
            gemini: dir.join("gemini"),
            grok: dir.join("grok"),
            opencode: dir.join("opencode"),
            opencode_config: dir.join("opencode-config"),
            others: Vec::new(),
        }
    }

    #[test]
    fn conversations_are_grouped_by_recorded_directory() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let project = homes.claude.join("projects/-w-my-app");
        write(
            &project.join("s1.jsonl"),
            "{\"type\":\"mode\"}\n{\"cwd\":\"/w/my-app\"}\n",
        );
        write(&project.join("s1/subagents/agent-a.jsonl"), "{}\n");
        write(&project.join("s2.jsonl"), "{}\n");
        write(&project.join("memory/MEMORY.md"), "x");
        let meta = |cwd: &str| {
            format!("{{\"type\":\"session_meta\",\"payload\":{{\"cwd\":\"{cwd}\"}}}}\n")
        };
        let rollout = |day: &str, kind: &str| {
            homes
                .codex
                .join(format!("{day}/rollout-2026-12-01T00-00-00-{ID}.{kind}"))
        };
        write(
            &rollout("sessions/2026/12/01", "jsonl.zst"),
            &meta("/w/api"),
        );
        write(&rollout("sessions/2026/12/02", "jsonl"), &meta("/w/api"));
        write(&rollout("archived_sessions", "jsonl"), "broken\n");
        write(&homes.codex.join("sessions/notes.txt"), "x");

        let mut groups = DiskScanner::default().conversations(&homes);
        let mut summary: Vec<_> = groups
            .iter()
            .map(|group| (group.cwd.clone(), group.conversations.len()))
            .collect();
        summary.sort();
        assert_eq!(
            summary,
            [
                (None, 1),
                (Some("/w/api".into()), 2),
                (Some("/w/my-app".into()), 2)
            ]
        );

        let claude = &mut groups[0].conversations;
        claude.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            claude[0].paths,
            [project.join("s1.jsonl"), project.join("s1")]
        );
        assert_eq!(claude[0].size.files, 2);
        assert_eq!(groups[1].conversations[0].session_id, ID);
    }

    fn uuid(number: u32) -> String {
        format!("00000000-0000-0000-0000-{number:012}")
    }

    /// agy の会話 `number` のファイル。
    fn agy_files(app: &Path, number: u32) -> [PathBuf; 3] {
        let id = uuid(number);
        [
            app.join(format!("annotations/{id}.pbtxt")),
            app.join(format!("brain/{id}")),
            app.join(format!("conversations/{id}.db")),
        ]
    }

    /// 行は、会話の番号、フォルダ、親の番号。フォルダが `NO_PROJECT` なら、プロジェクトなしにする。
    fn agy_app(app: &Path, rows: &[(u32, &str, Option<u32>)]) {
        fs::create_dir_all(app).unwrap();
        let db = rusqlite::Connection::open(app.join("conversation_summaries.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE conversation_summaries (conversation_id, workspace_uris TEXT NOT NULL,
               parent_conversation_id TEXT, app_data_dir, project_id, title)",
        )
        .unwrap();
        for (number, folder, parent) in rows {
            let [note, brain, steps] = agy_files(app, *number);
            write(&note, "1");
            write(&brain.join(".system_generated/logs/transcript.jsonl"), "12");
            write(&steps, "123");
            let (folders, project) = match *folder {
                "" => ("[]".to_owned(), ""),
                agy::NO_PROJECT => (String::new(), agy::NO_PROJECT),
                folder => (format!("[\"file://{folder}\"]"), "p"),
            };
            db.execute(
                "INSERT INTO conversation_summaries VALUES (?, ?, ?, '', ?, '題')",
                [
                    uuid(*number),
                    folders,
                    parent.map(uuid).unwrap_or_default(),
                    project.to_owned(),
                ],
            )
            .unwrap();
        }
    }

    fn found(homes: &HarnessHomes, harness: Harness) -> Vec<ConversationGroup> {
        let groups = DiskScanner::default().conversations(homes).into_iter();
        groups.filter(|group| group.harness == harness).collect()
    }

    #[test]
    fn agy_conversations_are_grouped_across_its_apps() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let cli = homes.gemini.join("antigravity-cli");
        let t3 = "userdata/providers/antigravity/a/antigravity-acp";
        let t3 = homes.t3[0].join(t3);
        let rows = [
            (1, "/w/api", None),
            (2, "", None),
            (11, agy::NO_PROJECT, None),
        ];
        agy_app(&cli, &rows);
        // 3 が始めた 4 と、4 が始めた 5。6 と 7 は、記録が壊れて親が輪になっている。
        let rows = [
            (3, "/w/api", None),
            (4, "/w/other", Some(3)),
            (5, "", Some(4)),
            (6, "/w/loop", Some(7)),
            (7, "/w/loop", Some(6)),
            (8, "/w/gone", Some(99)),
        ];
        agy_app(&t3, &rows);
        // 会話が消えた後の注釈と、会話でないもの。
        write(&agy_files(&cli, 9)[0], "1");
        write(&cli.join("brain/tmp/a"), "1");
        write(&cli.join("implicit/a.pb"), "1");
        // アプリの古い会話は、DB でなく `.pb` に手順が残っている。
        let old = homes
            .gemini
            .join("antigravity/conversations")
            .join(uuid(10) + ".pb");
        write(&old, "1");

        let groups = found(&homes, Harness::Agy);
        let summary: Vec<_> = groups
            .iter()
            .map(|group| {
                let ids = group.conversations.iter();
                let mut ids: Vec<_> = ids.map(|one| one.session_id.clone()).collect();
                ids.sort();
                (group.key.as_str(), ids)
            })
            .collect();
        let loops = summary.iter().find(|(key, _)| *key == "/w/loop").unwrap();
        assert_eq!(loops.1.len(), 2);
        let rest = summary.iter().filter(|(key, _)| *key != "/w/loop");
        let rest: Vec<_> = rest.cloned().collect();
        assert_eq!(
            rest,
            [
                // 場所を読めなかったものと、プロジェクトなしのものは、別にする。
                ("", vec![uuid(2), uuid(10)]),
                (agy::NO_PROJECT, vec![uuid(11)]),
                ("/w/api", vec![uuid(1), uuid(3)]),
                ("/w/gone", vec![uuid(8)]),
            ]
        );

        let no_project = groups.iter().filter(|group| group.has_no_project);
        let no_project: Vec<_> = no_project.map(|group| group.key.as_str()).collect();
        assert_eq!(no_project, [agy::NO_PROJECT]);

        let api = groups.iter().find(|group| group.key == "/w/api").unwrap();
        assert_eq!(api.location, t3);
        assert_eq!(api.conversations[0].paths.len(), 3);
        assert_eq!(api.conversations[0].size.bytes, 6);
        assert_eq!(api.conversations[0].root, cli);
        let parent = &api.conversations[1];
        assert_eq!(parent.children, [uuid(4), uuid(5)]);
        assert_eq!((parent.paths.len(), parent.size.files), (9, 9));
        assert_eq!(parent.root, t3);

        // 一覧の行からも、同じ会話を引ける。サブエージェントだけを移すことはしない。
        let log =
            |number| agy_files(&t3, number)[1].join(".system_generated/logs/transcript.jsonl");
        let same = conversation_at(&homes, Harness::Agy, &log(3)).unwrap();
        assert_eq!(same.paths, parent.paths);
        assert!(Path::new(&parent.name).starts_with(&t3));
        assert_eq!(conversation_at(&homes, Harness::Agy, &log(4)), None);
    }

    #[test]
    fn a_conversation_is_named_by_its_title_or_the_first_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let project = homes.claude.join("projects/-w");
        let said = r#"{"type":"user","timestamp":"2026-12-24T01:00:00Z","message":{"content":"始めの指示"}}"#;
        let titled = r#"{"type":"ai-title","aiTitle":"付いた題"}"#;
        write(&project.join("a.jsonl"), &format!("{said}\n{titled}\n"));
        write(&project.join("b.jsonl"), &format!("{said}\n"));

        let day = homes.codex.join("sessions/2026/12/24");
        let item = r#"{"type":"UserMessage","content":[{"type":"text","text":"始めの指示"}]}"#;
        let log = format!(
            r#"{{"type":"event_msg","timestamp":"2026-12-24T01:00:00Z","payload":{{"type":"item_completed","item":{item}}}}}"#
        ) + "\n";
        let name = |number| format!("rollout-2026-12-24T01-00-00-{}.jsonl", uuid(number));
        write(&day.join(name(1)), &log);
        let packed = compress_to_vec(log.as_bytes(), CompressionLevel::Fastest);
        fs::write(day.join(name(2) + ".zst"), packed).unwrap();

        agy_app(
            &homes.gemini.join("antigravity-cli"),
            &[(3, "/w/api", None)],
        );
        let grok = homes.grok.join("sessions/%2Fw");
        let info = r#""info":{"cwd":"/w"}"#;
        let titled = format!(r#"{{{info},"generated_title":"付いた題"}}"#);
        write(&grok.join("g1/summary.json"), &titled);
        write(&grok.join("g2/summary.json"), &format!("{{{info}}}"));
        let update = r#"{"sessionUpdate":"user_message_chunk","content":{"text":"始めの指示"}}"#;
        let update = format!(r#"{{"timestamp":1,"params":{{"update":{update}}}}}"#);
        write(&grok.join("g2/updates.jsonl"), &format!("{update}\n"));

        let named = |harness| {
            let groups = found(&homes, harness).into_iter();
            let all = groups.flat_map(|group| group.conversations);
            let mut named: Vec<_> = all.map(|one| (one.name.clone(), one.heading())).collect();
            named.sort();
            let named = named.into_iter().map(|(_, heading)| heading);
            named.collect::<Vec<_>>()
        };
        let (title, prompt) = (Some("付いた題".into()), Some("始めの指示".into()));
        let both = [title, prompt.clone()];
        assert_eq!(named(Harness::ClaudeCode), both);
        // 題名は別のファイルにあるので、`codex_thread_names` で補う。
        assert_eq!(named(Harness::Codex), [prompt.clone(), prompt]);
        assert_eq!(named(Harness::Agy), [Some("題".into())]);
        assert_eq!(named(Harness::Grok), both);
    }

    #[test]
    fn grok_conversations_include_their_subagents() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let folder = homes.grok.join("sessions/%2Fw%2Fapi");
        for id in ["g1", "g2", "g3"] {
            let summary = format!(r#"{{"info":{{"id":"{id}","cwd":"/w/api"}}}}"#);
            write(&folder.join(id).join("summary.json"), &summary);
            write(&folder.join(id).join("events.jsonl"), "{}\n");
        }
        write(&folder.join("g1/subagents/g2/meta.json"), "{}");
        write(&folder.join("prompt_history.jsonl"), "{}\n");
        write(&folder.join("cache/a"), "1");
        write(
            &homes.grok.join("sessions/%2Fempty/prompt_history.jsonl"),
            "{}\n",
        );
        write(&homes.grok.join("sessions/session_search.sqlite"), "1");

        let groups = found(&homes, Harness::Grok);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].cwd.as_deref(), Some(Path::new("/w/api")));
        assert_eq!(groups[0].location, folder);
        let summary: Vec<_> = groups[0]
            .conversations
            .iter()
            .map(|one| (one.session_id.as_str(), one.children.len(), one.size.files))
            .collect();
        assert_eq!(summary, [("g1", 1, 5), ("g3", 0, 2)]);
        let log = folder.join("g1/events.jsonl");
        let same = conversation_at(&homes, Harness::Grok, &log).unwrap();
        assert_eq!(same, groups[0].conversations[0]);
        assert_eq!(same.paths, [folder.join("g1"), folder.join("g2")]);
    }

    #[test]
    fn memories_list_only_real_folders_with_files() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let projects = homes.claude.join("projects");
        write(&projects.join("-w-a/memory/MEMORY.md"), "12345");
        write(&projects.join("-w-a/s.jsonl"), "{\"cwd\":\"/w/a\"}\n");
        fs::create_dir_all(projects.join("-w-b/memory")).unwrap();
        write(&homes.codex.join("memories/sub/a.md"), "123");
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            projects.join("-w-a/memory"),
            homes.codex.join("memories_v2"),
        )
        .unwrap();

        let memories = DiskScanner::default().memories(&homes);
        let summary: Vec<_> = memories
            .iter()
            .map(|memory| {
                let (name, size) = &memory.parts[0];
                (memory.cwd.as_deref(), name.as_str(), size.bytes)
            })
            .collect();
        assert_eq!(
            summary,
            [(Some(Path::new("/w/a")), "MEMORY.md", 5), (None, "sub/", 3)]
        );
    }

    /// メモリの場所、ディレクトリ、共通か、内訳の名前。
    type Found = (PathBuf, Option<PathBuf>, bool, Vec<String>);

    fn memories_of(homes: &HarnessHomes) -> Vec<Found> {
        let memories = DiskScanner::default().memories(homes).into_iter();
        let mut found: Vec<_> = memories
            .map(|memory| {
                assert!(memory.location.starts_with(&memory.root));
                let mut names: Vec<_> = memory.parts.into_iter().map(|(name, _)| name).collect();
                names.sort();
                (memory.location, memory.cwd, memory.is_shared, names)
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn grok_memories_are_listed_only_when_they_have_notes() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let root = homes.grok.join("memory-v2");
        // 有効にして起動しただけのもの。索引だけがある。
        for scope in ["global", "workspaces/new-1"] {
            for name in ["MEMORY.md", "index.sqlite", "archive/old.md"] {
                write(&root.join(scope).join(name), "1");
            }
        }
        assert_eq!(memories_of(&homes), []);

        write(&root.join("global/topics/style.md"), "1");
        let api = root.join("workspaces/api-1");
        write(&api.join("MEMORY.md"), "1");
        write(&api.join("observations/_inbox/a.md"), "1");
        write(&root.join("workspaces/gone-1/topics/a.md"), "1");
        // 作業ツリーとサブフォルダで動かした会話も、同じメモリを使う。
        for (id, cwd) in [
            ("1", "/w/api/apps/web"),
            ("2", "/w/api"),
            ("3", "/w/copy/api"),
        ] {
            let context = serde_json::json!({
                "memory_workspace_path": api, "working_directory": cwd, "other": 1,
            });
            let place = format!("sessions/{id}/{id}/prompt_context.json");
            write(&homes.grok.join(place), &context.to_string());
        }
        write(&homes.grok.join("sessions/4/4/prompt_context.json"), "{");

        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let global = ["MEMORY.md", "archive/", "index.sqlite", "topics/style.md"];
        assert_eq!(
            memories_of(&homes),
            [
                (root.join("global"), None, true, names(&global)),
                (
                    api,
                    Some("/w/api".into()),
                    false,
                    names(&["MEMORY.md", "observations/_inbox/a.md"]),
                ),
                // 会話が残っていなければ、どのディレクトリのものか分からない。
                (
                    root.join("workspaces/gone-1"),
                    None,
                    false,
                    names(&["topics/a.md"])
                ),
            ]
        );
    }

    #[test]
    fn opencode_has_one_memory_for_every_directory() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        let files = homes.opencode.join("files");
        // 有効にして起動しただけだと、空のフォルダができる。
        fs::create_dir_all(files.join("memory/projects")).unwrap();
        write(&files.join("docs/plan.md"), "1");
        assert_eq!(memories_of(&homes), []);

        write(&files.join("memory/user.md"), "1");
        write(&files.join("memory/projects/api/notes.md"), "1");
        let names = ["projects/api/notes.md", "user.md"].map(str::to_owned);
        let expected = (files.join("memory"), None, true, names.to_vec());
        assert_eq!(memories_of(&homes), [expected]);
    }

    #[test]
    fn opencode_conversations_are_read_from_its_database() {
        let dir = tempfile::tempdir().unwrap();
        let homes = homes(dir.path());
        assert_eq!(found(&homes, Harness::OpenCode), []);
        fs::create_dir_all(&homes.opencode).unwrap();
        let path = opencode::database(&homes.opencode);
        let db = rusqlite::Connection::open(&path).unwrap();
        // 知らない形なら、何も出さない。
        assert_eq!(found(&homes, Harness::OpenCode), []);
        db.execute_batch(
            "CREATE TABLE session_v2 (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
               time_updated INTEGER);
             CREATE TABLE session_message (session_id TEXT, data TEXT);
             CREATE TABLE session_part (session_id TEXT, data TEXT);
             INSERT INTO session_v2 VALUES ('a', NULL, '/w/api', '直して', 5),
               ('b', 'a', '/w/other', '調べて', 9), ('c', NULL, '/w/api', NULL, 3),
               ('d', NULL, '/w/web', '', 1);
             INSERT INTO session_message VALUES ('a', '1'), ('a', 'あ'), ('b', '12');
             INSERT INTO session_part VALUES ('a', '12345'), ('c', '1');",
        )
        .unwrap();

        let groups = found(&homes, Harness::OpenCode);
        let summary: Vec<_> = groups
            .iter()
            .map(|group| (group.key.as_str(), group.location.clone()))
            .collect();
        assert_eq!(summary, [("/w/api", path.clone()), ("/w/web", path)]);
        let summary: Vec<_> = groups[0]
            .conversations
            .iter()
            .map(|one| {
                let size = (one.size.bytes, one.size.modified_at);
                (&*one.name, one.title.as_deref(), one.children.len(), size)
            })
            .collect();
        // サブエージェントの分も合わせる。文字数ではなく、バイト数で数える。
        let expected = [("a", Some("直して"), 1, (11, 9)), ("c", None, 0, (1, 3))];
        assert_eq!(summary, expected);
        assert!(groups[0].conversations[0].paths.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn children_are_measured_with_everything_inside() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("made");
        write(&folder.join("a.md"), "1");
        write(&folder.join("sub/deep/b.md"), "123");
        write(&folder.join("sub/c.md"), "12");
        write(&dir.path().join("outside/d.md"), "12345");
        std::os::unix::fs::symlink(dir.path().join("outside"), folder.join("link")).unwrap();

        let mut children = children_of(&folder).unwrap();
        children.sort_by(|a, b| a.name.cmp(&b.name));
        let summary: Vec<_> = children
            .iter()
            .map(|child| (child.name.as_str(), child.is_folder, child.size.files))
            .collect();
        // リンクの先は数えない。
        let expected = [("a.md", false, 1), ("link", false, 1), ("sub", true, 2)];
        assert_eq!(summary, expected);
        assert_eq!(children[2].size.bytes, 5);
        assert!(children_of(&folder.join("none")).is_err());
    }

    #[test]
    fn stamps_notice_every_kind_of_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("memory");
        write(&root.join("a.md"), "1");
        let paths = [root.clone()];
        let before = stamps_of(&paths).unwrap();
        assert_eq!(before, stamps_of(&paths).unwrap());

        write(&root.join("sub/b.md"), "1");
        let added = stamps_of(&paths).unwrap();
        assert_ne!(before, added);
        // 同じ大きさの別のファイルに置き換わった。
        write(&dir.path().join("other"), "1");
        fs::rename(dir.path().join("other"), root.join("a.md")).unwrap();
        assert_ne!(added, stamps_of(&paths).unwrap());
        assert!(stamps_of(&[dir.path().join("none")]).is_err());
    }
}
