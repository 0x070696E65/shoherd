//! CLI とデスクトップアプリで共有する型。

use std::path::PathBuf;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Harness {
    ClaudeCode,
    Codex,
}

impl Harness {
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
        }
    }
}

/// ハーネスが会話ログを保存するディレクトリと、その検出結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogSource {
    pub harness: Harness,
    pub label: &'static str,
    pub path: PathBuf,
    #[serde(flatten)]
    pub state: SourceState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum SourceState {
    /// `unreadable` は、権限などで読めず件数に含められなかった項目の数。
    Found {
        log_files: u64,
        unreadable: u64,
    },
    Missing,
    Unreadable {
        reason: String,
    },
}
