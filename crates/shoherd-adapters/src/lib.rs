//! 各ハーネスのローカルデータを読み取り専用で調べる。
//!
//! 書き込みは一切しない。状態の判定は `shoherd-core` に任せる。

mod agy;
mod calls;
mod claude;
mod cmux;
mod codex;
mod codex_server;
mod commands;
mod context;
mod discover;
mod disk;
mod find;
mod folders;
pub mod git;
mod gpu;
mod grok;
mod heap;
mod lines;
mod listed;
mod log;
mod made;
mod names;
#[cfg(any(target_os = "macos", test))]
mod nettop;
mod opencode;
mod orca;
mod process;
mod proto;
mod servers;
mod sqlite;
mod t3;
mod tally;
#[cfg(unix)]
mod terminal;
mod tool_data;
mod traffic;

use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use shoherd_core::{Harness, LogSource, SourceState};

pub use agy::{AgyConversation, AgyReader, is_agy};
pub use calls::{CallReader, read_contents};
pub use claude::{ClaudeProcess, claude_processes};
pub use cmux::{CmuxReader, CmuxSurface};
pub use codex_server::CodexServers;
pub use commands::CommandStore;
pub use context::{context_files, read_context, read_remarks};
pub use discover::{LogFile, recent_logs};
pub use disk::{
    Conversation, ConversationGroup, DiskScanner, FileStamp, Memory, Size, Stamps, children_of,
    conversation_at, conversation_stamps, folder_stamp, free_space, size_of, stamps_of,
};
pub use find::{FoundConversation, find_conversations};
pub use folders::MadeFolder;
pub use grok::{GrokConversation, GrokReader, is_grok};
pub use heap::give_back_memory;
pub use listed::ListedFile;
pub use log::{LogTail, codex_thread_names, read_facts};
pub use made::{Made, MadeReader};
pub use names::{Resolver, SystemResolver};
pub use opencode::{
    OpenCodeReader, database as opencode_database, is_opencode,
    is_signed_in as is_signed_in_to_opencode,
};
pub use orca::{OrcaData, OrcaReader, is_orca, orca_home};
pub use process::{
    ProcessInfo, ProcessPlace, ProcessSource, ProcessTable, SystemProcesses, is_codex,
};
pub use servers::{McpEntry, mcp_entry, mcp_hosts, open_code_config, project_mcp_entries};
pub use t3::{T3Child, T3Data, T3Pending, T3Reader, T3Thread, environment_id, is_t3, t3_home};
pub use tally::Tally;
#[cfg(unix)]
pub use terminal::open_terminal;
pub use tool_data::{ToolData, claude_desktop_home, tool_data};
pub use traffic::{Moment, SystemTraffic, TrafficSource};

/// 各ハーネスのデータを置くディレクトリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessHomes {
    pub claude: PathBuf,
    pub codex: PathBuf,
    /// T3 Code。最初が、ふだん使うもの。サーバーごとに分けられる
    pub t3: Vec<PathBuf>,
    /// Orca。`t3` と同じく、サーバーごとに分けられる
    pub orca: Vec<PathBuf>,
    pub cmux: PathBuf,
    pub gemini: PathBuf,
    pub grok: PathBuf,
    /// OpenCode のデータ。設定やキャッシュは、別の場所にある
    pub opencode: PathBuf,
    pub opencode_config: PathBuf,
    /// 別のアカウントで使う、Claude Code と Codex の場所
    pub others: Vec<(Harness, PathBuf)>,
}

impl HarnessHomes {
    /// 環境変数 `CLAUDE_CONFIG_DIR`、`CODEX_HOME`、`GROK_HOME`、`T3CODE_HOME`、`ORCA_USER_DATA_PATH` などを優先し、なければホームの中の決まった場所を使う。
    pub fn from_env() -> io::Result<Self> {
        let home = env::home_dir().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "cannot find the home directory")
        })?;

        Ok(Self::resolve(&home, |name| env::var_os(name)))
    }

    fn resolve(home: &Path, variable: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name: &str| variable(name).filter(|value| !value.is_empty());
        let pick =
            |name: &str, default: &str| set(name).map_or_else(|| home.join(default), PathBuf::from);
        let orca = if cfg!(target_os = "macos") {
            home.join("Library/Application Support/orca")
        } else {
            pick("XDG_CONFIG_HOME", ".config").join("orca")
        };

        Self {
            claude: pick("CLAUDE_CONFIG_DIR", ".claude"),
            codex: pick("CODEX_HOME", ".codex"),
            t3: vec![pick("T3CODE_HOME", ".t3")],
            orca: vec![set("ORCA_USER_DATA_PATH").map_or(orca, PathBuf::from)],
            cmux: home.join(".cmuxterm"),
            gemini: home.join(".gemini"),
            grok: pick("GROK_HOME", ".grok"),
            opencode: pick("XDG_DATA_HOME", ".local/share").join("opencode"),
            opencode_config: pick("XDG_CONFIG_HOME", ".config").join("opencode"),
            others: Vec::new(),
        }
    }

    /// `harness` のデータを置く場所。最初が、ふだん使うもの。
    pub fn of(&self, harness: Harness) -> impl Iterator<Item = &Path> {
        let others = self.others.iter().filter(move |(one, _)| *one == harness);
        std::iter::once(self.main(harness)).chain(others.map(|(_, path)| path.as_path()))
    }

    /// ふだん使う場所。
    pub fn main(&self, harness: Harness) -> &Path {
        match harness {
            Harness::ClaudeCode => &self.claude,
            Harness::Codex => &self.codex,
            Harness::Agy => &self.gemini,
            Harness::Grok => &self.grok,
            Harness::OpenCode => &self.opencode,
        }
    }

    /// それぞれの場所の中の `name`。
    ///
    /// アカウントを分けても、会話のフォルダはリンクで共有していることがある。同じものは1度だけ返す。
    pub fn folders(&self, harness: Harness, name: &str) -> Vec<PathBuf> {
        let mut folders: Vec<_> = self.of(harness).map(|home| home.join(name)).collect();
        if folders.len() > 1 {
            let mut seen = HashSet::new();
            folders.retain(|folder| seen.insert(folder.canonicalize().unwrap_or(folder.clone())));
        }
        folders
    }

    /// `path` が入っている場所。どこにも入っていなければ、ふだん使うもの。
    pub fn holding(&self, harness: Harness, path: &Path) -> &Path {
        let holding = self.of(harness).filter(|home| path.starts_with(home));
        // 場所の中に、別の場所が入っていることもある。
        let nearest = holding.max_by_key(|home| home.components().count());
        nearest.unwrap_or_else(|| self.main(harness))
    }
}

/// 会話ログの保存先を調べ、ログファイル（`.jsonl`）の数を数える。
pub fn detect_log_sources(homes: &HarnessHomes) -> Vec<LogSource> {
    let (claude, codex) = (homes.claude.join("projects"), homes.codex.join("sessions"));
    [
        (Harness::ClaudeCode, inspect(&claude), claude),
        (Harness::Codex, inspect(&codex), codex),
        (
            Harness::Agy,
            inspect_mixed(homes, Harness::Agy),
            homes.gemini.clone(),
        ),
        (
            Harness::Grok,
            inspect_mixed(homes, Harness::Grok),
            homes.grok.clone(),
        ),
        (
            Harness::OpenCode,
            inspect_database(&homes.opencode),
            homes.opencode.clone(),
        ),
    ]
    .into_iter()
    .map(|(harness, state, path)| LogSource {
        harness,
        label: harness.label(),
        state,
        path,
    })
    .collect()
}

/// 会話のフォルダに、会話ログのほかの `.jsonl` も入っているとき。
fn inspect_mixed(homes: &HarnessHomes, harness: Harness) -> SourceState {
    match recent_logs(homes, harness, |_| true).len() {
        0 => SourceState::Missing,
        found => SourceState::Found {
            log_files: found as u64,
            unreadable: 0,
        },
    }
}

/// 会話が、1つの DB にまとまっているとき。
fn inspect_database(data: &Path) -> SourceState {
    match opencode::count(&opencode::database(data)) {
        Ok(0) => SourceState::Missing,
        Ok(log_files) => SourceState::Found {
            log_files,
            unreadable: 0,
        },
        Err(error) => SourceState::Unreadable {
            reason: error.to_string(),
        },
    }
}

fn inspect(root: &Path) -> SourceState {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return SourceState::Missing,
        Err(error) => {
            return SourceState::Unreadable {
                reason: error.to_string(),
            };
        }
    };

    let (mut log_files, mut unreadable) = (0, 0);
    let mut pending = vec![entries];
    while let Some(entries) = pending.pop() {
        for entry in entries {
            // file_type はリンク先をたどらないため、シンボリックリンクは数えない。
            let Ok((path, kind)) = entry.and_then(|e| Ok((e.path(), e.file_type()?))) else {
                unreadable += 1;
                continue;
            };

            if kind.is_dir() {
                match fs::read_dir(&path) {
                    Ok(children) => pending.push(children),
                    // 数えている間に消えたディレクトリは、読めなかった項目として扱わない。
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => unreadable += 1,
                }
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "jsonl") {
                log_files += 1;
            }
        }
    }

    SourceState::Found {
        log_files,
        unreadable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}\n").unwrap();
    }

    #[test]
    fn counts_only_log_files_under_each_harness() {
        let home = tempfile::tempdir().unwrap();
        let homes = HarnessHomes::resolve(home.path(), |_| None);
        write(homes.claude.join("projects/-projects-my-app/a.jsonl"));
        write(
            homes
                .claude
                .join("projects/-projects-my-app/memory/MEMORY.md"),
        );
        write(homes.claude.join("history.jsonl"));
        write(homes.codex.join("sessions/2026/12/24/rollout-a.jsonl"));
        write(homes.codex.join("sessions/2026/12/23/rollout-b.jsonl"));
        let logs = homes
            .gemini
            .join("antigravity-cli/brain/c1/.system_generated/logs");
        write(logs.join("transcript.jsonl"));
        write(logs.join("transcript_full.jsonl"));
        let grok = homes.grok.join("sessions/%2Fw/g1");
        write(grok.join("events.jsonl"));
        write(grok.join("updates.jsonl"));

        let states: Vec<_> = detect_log_sources(&homes)
            .into_iter()
            .map(|source| (source.harness, source.state))
            .collect();

        let found = |log_files| SourceState::Found {
            log_files,
            unreadable: 0,
        };
        assert_eq!(
            states,
            [
                (Harness::ClaudeCode, found(1)),
                (Harness::Codex, found(2)),
                (Harness::Agy, found(1)),
                (Harness::Grok, found(1)),
                (Harness::OpenCode, SourceState::Missing),
            ]
        );
    }

    #[test]
    fn missing_directory_is_reported_as_missing() {
        let home = tempfile::tempdir().unwrap();
        let homes = HarnessHomes::resolve(home.path(), |_| None);

        assert!(
            detect_log_sources(&homes)
                .iter()
                .all(|source| source.state == SourceState::Missing)
        );
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_not_followed() {
        let home = tempfile::tempdir().unwrap();
        let homes = HarnessHomes::resolve(home.path(), |_| None);
        write(homes.claude.join("projects/app/a.jsonl"));
        std::os::unix::fs::symlink(
            homes.claude.join("projects"),
            homes.claude.join("projects/app/loop"),
        )
        .unwrap();

        assert_eq!(
            inspect(&homes.claude.join("projects")),
            SourceState::Found {
                log_files: 1,
                unreadable: 0
            }
        );
    }

    #[test]
    fn environment_overrides_default_unless_empty() {
        let homes = HarnessHomes::resolve(Path::new("/home/me"), |name| {
            let value = match name {
                "CLAUDE_CONFIG_DIR" => "/data/claude",
                "CODEX_HOME" => "",
                "T3CODE_HOME" => "/data/t3",
                "ORCA_USER_DATA_PATH" => "/data/orca",
                "XDG_DATA_HOME" => "/data/share",
                _ => return None,
            };
            Some(value.into())
        });

        assert_eq!(homes.claude, Path::new("/data/claude"));
        assert_eq!(homes.codex, Path::new("/home/me/.codex"));
        assert_eq!(homes.t3, [Path::new("/data/t3")]);
        assert_eq!(homes.orca, [Path::new("/data/orca")]);
        assert_eq!(homes.opencode, Path::new("/data/share/opencode"));
    }
}
