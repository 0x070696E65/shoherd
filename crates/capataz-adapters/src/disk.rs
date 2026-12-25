//! 会話メモリ、会話履歴、データベースの場所と容量。

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, Metadata};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use capataz_core::{Harness, Millis};
use ruzstd::decoding::StreamingDecoder;
use serde::Deserialize;

use crate::HarnessHomes;
use crate::discover::{entries, to_millis};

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
    fn add(&mut self, metadata: &Metadata) {
        self.bytes += metadata.len();
        self.allocated += allocated(metadata);
        self.files += 1;
        let modified_at = to_millis(metadata.modified()).unwrap_or_default();
        self.modified_at = self.modified_at.max(modified_at);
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
    let mut size = Size::default();
    walk(path, &mut |_, metadata| size.add(metadata));
    size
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

fn walk(path: &Path, each: &mut impl FnMut(&Path, &Metadata)) {
    // 調べている間に消えたものと、読めないものは数えない。
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if metadata.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            walk(&entry.path(), each);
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

/// 会話メモリのフォルダ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    pub harness: Harness,
    /// 対象のディレクトリ。Codex は全体で共通なので `None`
    pub cwd: Option<PathBuf>,
    pub location: PathBuf,
    /// 直下のファイルとフォルダの名前と容量
    pub parts: Vec<(String, Size)>,
}

/// 1つの会話。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub harness: Harness,
    pub session_id: String,
    pub name: String,
    /// 会話ログと、同じ名前のフォルダ
    pub paths: Vec<PathBuf>,
    pub size: Size,
}

/// 作業ディレクトリごとの会話履歴。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationGroup {
    pub harness: Harness,
    pub key: String,
    pub cwd: Option<PathBuf>,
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
        for (project, _) in entries(&homes.claude.join("projects"), true) {
            let location = project.join("memory");
            let parts = parts_of(&location);
            if !parts.is_empty() {
                found.push(Memory {
                    harness: Harness::ClaudeCode,
                    cwd: self.claude_cwd(&project),
                    location,
                    parts,
                });
            }
        }
        for name in ["memories", "memories_v2"] {
            let location = homes.codex.join(name);
            let parts = parts_of(&location);
            if !parts.is_empty() {
                found.push(Memory {
                    harness: Harness::Codex,
                    cwd: None,
                    location,
                    parts,
                });
            }
        }
        found
    }

    pub fn conversations(&mut self, homes: &HarnessHomes) -> Vec<ConversationGroup> {
        let mut groups = Vec::new();
        for (project, _) in entries(&homes.claude.join("projects"), true) {
            let conversations: Vec<_> = entries(&project, false)
                .filter(|(path, _)| path.extension().is_some_and(|kind| kind == "jsonl"))
                .filter_map(|(path, _)| claude_conversation(path))
                .collect();
            if !conversations.is_empty() {
                groups.push(ConversationGroup {
                    harness: Harness::ClaudeCode,
                    key: name_of(&project),
                    cwd: self.claude_cwd(&project),
                    location: project,
                    conversations,
                });
            }
        }

        let mut codex: BTreeMap<Option<PathBuf>, Vec<Conversation>> = BTreeMap::new();
        for root in ["sessions", "archived_sessions"] {
            let root = homes.codex.join(root);
            walk(&root, &mut |path, metadata| {
                if let Some(conversation) = codex_conversation(&root, path, metadata) {
                    let cwd = self.cwd(path, codex_cwd);
                    codex.entry(cwd).or_default().push(conversation);
                }
            });
        }
        groups.extend(codex.into_iter().map(|(cwd, conversations)| {
            ConversationGroup {
                harness: Harness::Codex,
                key: cwd
                    .as_ref()
                    .map_or_else(String::new, |cwd| cwd.display().to_string()),
                cwd,
                location: homes.codex.join("sessions"),
                conversations,
            }
        }));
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

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn parts_of(dir: &Path) -> Vec<(String, Size)> {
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
    match harness {
        Harness::ClaudeCode => claude_conversation(log.to_owned()),
        Harness::Codex => codex_conversation(&homes.codex, log, &fs::symlink_metadata(log).ok()?),
        // 一覧の DB にも行があり、ファイルだけを移すと壊れる。
        Harness::Agy | Harness::Grok => None,
    }
}

fn claude_conversation(path: PathBuf) -> Option<Conversation> {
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
        name,
        paths,
        size,
    })
}

fn codex_conversation(root: &Path, path: &Path, metadata: &Metadata) -> Option<Conversation> {
    let file = name_of(path);
    let stem = file
        .strip_suffix(".jsonl")
        .or_else(|| file.strip_suffix(".jsonl.zst"))?;
    if !stem.starts_with("rollout-") {
        return None;
    }
    // rollout-<日時>-<セッション ID>
    let session_id = stem.get(stem.len().checked_sub(36)?..)?.to_owned();
    let mut size = Size::default();
    size.add(metadata);
    Some(Conversation {
        harness: Harness::Codex,
        session_id,
        name: path.strip_prefix(root).ok()?.display().to_string(),
        paths: vec![path.to_owned()],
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
            t3: dir.join("t3"),
            cmux: dir.join("cmux"),
            gemini: dir.join("gemini"),
            grok: dir.join("grok"),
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
