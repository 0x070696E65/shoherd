//! 容量の画面に渡す型。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Harness, Millis};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskView {
    Storage,
    Memory,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskKind {
    CreatedFolder,
    Sqlite,
    VirtualMachine,
    Program,
    Cache,
    Log,
    Attachment,
    Other,
    Memory,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskSource {
    ClaudeCode,
    Codex,
    #[serde(rename = "t3-code")]
    T3Code,
    ClaudeDesktop,
    Cmux,
    Orca,
    Agy,
    Grok,
    #[serde(rename = "opencode")]
    OpenCode,
}

impl DiskSource {
    pub const ALL: [Self; 9] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::T3Code,
        Self::ClaudeDesktop,
        Self::Cmux,
        Self::Orca,
        Self::Agy,
        Self::Grok,
        Self::OpenCode,
    ];

    /// `shoherd` コマンドの引数に使う名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::T3Code => "t3-code",
            Self::ClaudeDesktop => "claude-desktop",
            Self::Cmux => "cmux",
            Self::Orca => "orca",
            Self::Agy => "agy",
            Self::Grok => "grok",
            Self::OpenCode => "opencode",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::T3Code => "T3 Code",
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Cmux => "cmux",
            Self::Orca => "Orca",
            Self::Agy => "Antigravity (agy)",
            Self::Grok => "Grok",
            Self::OpenCode => "OpenCode",
        }
    }
}

impl From<Harness> for DiskSource {
    fn from(harness: Harness) -> Self {
        match harness {
            Harness::ClaudeCode => Self::ClaudeCode,
            Harness::Codex => Self::Codex,
            Harness::Agy => Self::Agy,
            Harness::Grok => Self::Grok,
            Harness::OpenCode => Self::OpenCode,
        }
    }
}

/// 行をまとめてゴミ箱に移せない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskLock {
    /// 個別に消すと壊れるデータベース
    Database,
    /// ツールが自分で管理しているデータ
    Managed,
    /// 元に戻せないので、内訳から1件ずつ消す会話
    OneByOne,
}

/// エージェントが作ったフォルダの種類。移すと何を失うかが違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FolderKind {
    /// ビルドやインストールで作り直せる
    Rebuildable,
    /// `git worktree` で作った作業ツリー。コミットしていない変更が入っていることがある
    Worktree,
    /// 作り直せるか分からない
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskPart {
    /// 1行の中で重ならない
    pub name: String,
    /// 名前の代わりに見せる、会話の題名
    pub title: Option<String>,
    pub bytes: u64,
    /// 会話と、作ったフォルダの中のファイルが持つ
    pub modified_at: Option<Millis>,
    /// テキストエディタで開けるファイルか
    pub editable: bool,
}

/// エージェントが作ったフォルダの中の、1段分。フォルダの名前は `/` で終わる
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskFolder {
    /// 多いときは大きいものだけ
    pub parts: Vec<DiskPart>,
    /// 省略する前の件数
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskEntry {
    pub id: String,
    pub source: DiskSource,
    pub kind: DiskKind,
    /// 表示するパス。全ディレクトリで共通のものと、元のディレクトリが分からないものは `None`
    pub path: Option<PathBuf>,
    /// プロジェクトを選ばずに始めた会話か。`path` が `None` でも、読めなかったのではない
    pub has_no_project: bool,
    /// すべてのディレクトリで共通のものか。`path` が `None` でも、読めなかったのではない
    pub is_shared: bool,
    /// 実際に開く場所
    pub location: PathBuf,
    /// 作成したセッションの作業名
    pub title: Option<String>,
    pub bytes: u64,
    pub modified_at: Option<Millis>,
    /// 内訳。多いときは大きいものだけ
    pub parts: Vec<DiskPart>,
    /// 省略する前の内訳の件数
    pub count: usize,
    pub lock: Option<DiskLock>,
    /// エージェントが作ったフォルダだけが持つ
    pub folder: Option<FolderKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskReport {
    /// まだ一度も調べ終わっていなければ `None`
    pub measured_at: Option<Millis>,
    pub entries: Vec<DiskEntry>,
    /// 調べている途中なら、その進み具合
    pub scanning: Option<Progress>,
    pub free: Option<u64>,
    pub total: Option<u64>,
}

/// 使用中の可能性があり、移動の対象から外した理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InUse {
    /// 動いているプロセスが使っている
    Running,
    /// 動いているか確かめられない
    Unknown,
    /// フォルダを使うプロジェクトで、プロセスが動いている。確かめられないときも含む
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPlan {
    pub plan_id: u64,
    pub count: usize,
    pub bytes: u64,
    /// 対象から外したものの理由と件数
    pub in_use: Vec<(InUse, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupResult {
    /// 確認したときと内容が違ったため、何も移さなかった
    pub aborted: bool,
    pub moved: usize,
    pub failed: usize,
    /// 確認した後に使われ始めたため、外した会話
    pub skipped: usize,
}
