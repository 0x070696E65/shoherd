//! 監視する会話ログの一覧。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use shoherd_core::{Harness, Millis};

use crate::HarnessHomes;
use crate::agy::{conversation_of, transcripts};
use crate::grok::{conversation_id, event_logs};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub harness: Harness,
    pub path: PathBuf,
    pub modified_at: Millis,
    /// Claude Code のサブエージェントが最後に書いた時刻
    pub subagent_at: Option<Millis>,
}

impl LogFile {
    /// Codex のほかでは、セッション ID になる。
    pub fn stem(&self) -> &str {
        let stem = match self.harness {
            Harness::Agy => conversation_of(&self.path).map(|(_, id)| id),
            Harness::Grok => conversation_id(&self.path),
            Harness::OpenCode => self.path.file_name().and_then(|name| name.to_str()),
            Harness::ClaudeCode | Harness::Codex => {
                self.path.file_stem().and_then(|stem| stem.to_str())
            }
        };
        stem.unwrap_or_default()
    }
}

/// `keep` に当てはまる会話ログ。読めないフォルダは飛ばす。`keep` の時点では `subagent_at` は空。
pub fn recent_logs(
    homes: &HarnessHomes,
    harness: Harness,
    keep: impl Fn(&LogFile) -> bool,
) -> Vec<LogFile> {
    let mut logs = Vec::new();
    let mut push = |path: PathBuf, modified_at| {
        let mut log = LogFile {
            harness,
            path,
            modified_at,
            subagent_at: None,
        };
        if !keep(&log) {
            return;
        }
        // 残すものだけを調べる。すべてのログについてフォルダを開くと、監視の負荷の3割を占める。
        if harness == Harness::ClaudeCode {
            let folder = log.path.with_extension("").join("subagents");
            log.subagent_at = entries(&folder, false).map(|(_, at)| at).max();
        }
        logs.push(log);
    };

    match harness {
        Harness::ClaudeCode => {
            let projects = homes.folders(harness, "projects");
            for (project, _) in projects.iter().flat_map(|folder| entries(folder, true)) {
                for (path, modified_at) in entries(&project, false) {
                    if is_jsonl(&path) {
                        push(path, modified_at);
                    }
                }
            }
        }
        Harness::Codex => {
            // sessions/<年>/<月>/<日>/rollout-*.jsonl
            let sessions = homes.folders(harness, "sessions");
            for (year, _) in sessions.iter().flat_map(|folder| entries(folder, true)) {
                for (month, _) in entries(&year, true) {
                    for (day, _) in entries(&month, true) {
                        for (path, modified_at) in entries(&day, false) {
                            if is_jsonl(&path) {
                                push(path, modified_at);
                            }
                        }
                    }
                }
            }
        }
        Harness::Agy => transcripts(homes).for_each(|(path, at)| push(path, at)),
        Harness::Grok => event_logs(homes).for_each(|(path, at)| push(path, at)),
        // 会話ごとのファイルがない。
        Harness::OpenCode => {}
    }
    logs
}

/// 直下のフォルダかファイルと、その更新時刻。シンボリックリンクは含めない。
pub(crate) fn entries(
    dir: &Path,
    folders: bool,
) -> impl Iterator<Item = (PathBuf, Millis)> + use<> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(move |entry| {
            let entry = entry.ok()?;
            let kind = entry.file_type().ok()?;
            if folders {
                return kind.is_dir().then(|| (entry.path(), 0));
            }
            if !kind.is_file() {
                return None;
            }
            let modified = entry.metadata().and_then(|metadata| metadata.modified());
            Some((entry.path(), to_millis(modified).ok()?))
        })
}

/// ファイルの更新時刻。ないか、ファイルでなければ `None`
pub(crate) fn modified_at(path: &Path) -> Option<Millis> {
    let metadata = fs::symlink_metadata(path).ok()?;
    let modified = metadata.is_file().then(|| metadata.modified())?;
    to_millis(modified).ok()
}

fn is_jsonl(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "jsonl")
}

pub(crate) fn to_millis(time: io::Result<SystemTime>) -> io::Result<Millis> {
    let elapsed = time?.duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok(Millis::try_from(elapsed.as_millis()).unwrap_or(Millis::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}\n").unwrap();
    }

    #[test]
    fn subagent_logs_are_attached_to_their_session() {
        let dir = tempfile::tempdir().unwrap();
        let homes = HarnessHomes {
            claude: dir.path().join("claude"),
            codex: dir.path().join("codex"),
            t3: vec![dir.path().join("t3")],
            orca: Vec::new(),
            cmux: dir.path().join("cmux"),
            gemini: dir.path().join("gemini"),
            grok: dir.path().join("grok"),
            opencode: dir.path().join("opencode"),
            opencode_config: dir.path().join("opencode-config"),
            others: Vec::new(),
        };
        let project = homes.claude.join("projects/-w-app");
        write(project.join("s1.jsonl"));
        write(project.join("s1/subagents/agent-a.jsonl"));
        write(project.join("s2.jsonl"));
        write(project.join("memory/MEMORY.md"));
        write(homes.codex.join("sessions/2026/12/24/rollout-a.jsonl"));
        write(homes.codex.join("sessions/2026/12/01/rollout-b.jsonl.zst"));

        let mut claude: Vec<_> = recent_logs(&homes, Harness::ClaudeCode, |_| true)
            .into_iter()
            .map(|log| (log.stem().to_owned(), log.subagent_at.is_some()))
            .collect();
        claude.sort();
        assert_eq!(claude, [("s1".into(), true), ("s2".into(), false)]);

        let codex = recent_logs(&homes, Harness::Codex, |_| true);
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].stem(), "rollout-a");
        assert!(recent_logs(&homes, Harness::Codex, |_| false).is_empty());
    }
}
