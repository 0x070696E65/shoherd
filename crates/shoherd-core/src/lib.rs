//! CLI とデスクトップアプリで共有する型と、状態の判定。
//!
//! ここではファイルやプロセスに触らない。

mod alerts;
mod attention;
mod contents;
mod context;
mod disk;
mod footprint;
mod icon;
mod judge;
mod load;
mod mask;
mod network;
mod preset;
mod report;
mod session;
mod sheep;
mod text;
mod tone;
mod traffic;

pub use alerts::{Alert, AlertKind, AlertTracker};
pub use attention::{Attention, Look};
pub use contents::{Contents, Piece, PieceKind};
pub use context::{
    Author, Context, ContextDraft, ContextEntry, ContextPart, IMAGE_TOKENS, PartKind, Remark,
    estimate,
};
pub use disk::*;
pub use footprint::{Footprint, Recent, total_gpu};
pub use icon::{IconArt, IconDesign, icon_png, icon_schema, line_alpha, painted};
pub use judge::{Judged, Thresholds, judge};
pub use load::Load;
pub use mask::mask;
pub use network::{
    Action, ActionKind, Call, Exchange, Failure, Material, Measured, ModelCall, exchanges, host_of,
    model_hosts,
};
pub use preset::{IconPreset, SoundPreset};
pub use report::{CategoryReport, ContextReport, Count, Estimate, Source, ToolReport};
pub use session::*;
pub use sheep::sheep;
pub use text::{display_line, first_line, plain_text};
pub use tone::{Recipe, recipe_schema};
pub use traffic::{Counter, Flow, Kin, Meter, Route, Series, Trip, Trips, Usage};

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Harness {
    ClaudeCode,
    Codex,
    /// Antigravity の CLI と、同じ形で会話を保存するデスクトップアプリ
    Agy,
    /// Grok Build の CLI
    Grok,
    #[serde(rename = "opencode")]
    OpenCode,
}

impl Harness {
    /// セッション ID の前に付ける名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Agy => "agy",
            Self::Grok => "grok",
            Self::OpenCode => "opencode",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Agy => "agy",
            Self::Grok => "Grok",
            Self::OpenCode => "OpenCode",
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
