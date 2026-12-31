//! ログとプロセスから取り出した事実と、画面に渡すセッションの型。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Footprint, Harness};

/// 1970年からのミリ秒。
pub type Millis = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Running,
    Compacting,
    Waiting,
    Stalled,
    Limited,
    Orphan,
    Interrupted,
    Stopped,
    Completed,
}

impl Status {
    /// 処理が続いていて、経過時間が伸びる状態。
    pub fn is_processing(self) -> bool {
        matches!(self, Self::Running | Self::Compacting | Self::Stalled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LimitKind {
    /// プランの利用上限
    Usage,
    Rate,
    Context,
    /// 制限だと分かるが、種類までは記録されていない
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    Normal,
    Interrupted,
    Limited {
        kind: LimitKind,
        resets_at: Option<Millis>,
    },
    Failed,
}

/// 指示を受けてから応答を終えるまでの1回の処理。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// ログの末尾だけを読み、開始が見つからないときは `None`。
    pub started_at: Option<Millis>,
    pub ended: Option<(Millis, TurnEnd)>,
}

/// ツールの名前と、主な引数（コマンド、パス、URL など）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolCall {
    pub name: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingTool {
    pub id: String,
    pub call: ToolCall,
    pub started_at: Millis,
    /// ツールに指定された制限時間（ミリ秒）
    pub timeout: Option<Millis>,
    /// 利用者の答えを待つツールの質問文
    pub question: Option<String>,
    /// 動かす前に、利用者の許可が要るか。許可されたかは、ログからは分からない
    pub needs_approval: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub minutes: Option<u64>,
    pub used_percent: f64,
    pub resets_at: Option<Millis>,
}

/// 1つの会話ログから取り出した事実。
#[derive(Debug, Clone, Default)]
pub struct LogFacts {
    pub session_id: String,
    pub title: Option<String>,
    /// 最初の指示の、文字のある最初の行。貼り付けた長い文を覚え続けないよう、残りは捨てる
    pub first_prompt: Option<String>,
    pub cwd: Option<PathBuf>,
    /// 会話を作った時刻。Codex のログにだけある
    pub created_at: Option<Millis>,
    /// 起動元（Claude Code の `entrypoint`、Codex の `originator`）
    pub launcher: Option<String>,
    /// 他のセッションから作られ、一覧に出さないもの
    pub is_subagent: bool,
    /// まだ1度も処理が始まっていなければ `None`
    pub turn: Option<Turn>,
    /// 終わりの記録が、分岐したときに元の会話から写されたものか。この会話で終わったのではない
    pub end_is_copied: bool,
    pub compacting: bool,
    pub pending: Vec<PendingTool>,
    pub last_tool: Option<ToolCall>,
    pub last_text: Option<String>,
    pub last_io: Millis,
    pub context_tokens: Option<u64>,
    pub usage: Vec<UsageWindow>,
    /// 終わったという通知がまだ来ていないバックグラウンドのエージェントと、その起動時刻
    pub background_agents: BTreeMap<String, Millis>,
    /// バックグラウンドのコマンドを起動した時刻
    pub background_commands: Vec<Millis>,
    /// 今の処理で変更したファイル
    pub edited_files: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Liveness {
    Alive,
    Ended {
        since: Millis,
    },
    #[default]
    Unknown,
}

/// 停止操作やハーネスの終了のあとに残った子プロセス。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Leftover {
    pub pid: u32,
    pub command: String,
}

/// ハーネスが、今どうしているか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Busy,
    Idle,
    /// 許可か答えを、利用者に求めている。求めた時刻が分からなければ `None`
    Asking {
        since: Option<Millis>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct ProcessFacts {
    pub liveness: Liveness,
    /// ハーネスの記録から分かったこと。取れないときは `None`
    pub activity: Option<Activity>,
    pub leftovers: Vec<Leftover>,
}

/// 2行目に出す文の材料。文の形は、画面と CLI がそれぞれの言語で組み立てる。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Summary {
    /// 該当する情報がない
    None,
    /// 今の処理で、まだ文もツールも出していない
    Thinking,
    Tool {
        call: ToolCall,
    },
    Text {
        text: String,
    },
    Question {
        text: String,
    },
    Compacting,
    BackgroundAgents {
        count: usize,
    },
    /// 結果を受けて再開すると、エージェントが宣言した裏の処理
    BackgroundTasks {
        count: usize,
    },
    NoOutput {
        call: Option<ToolCall>,
        since: Millis,
    },
    Limited {
        limit: LimitKind,
        resets_at: Option<Millis>,
    },
    Orphan {
        leftovers: Vec<Leftover>,
    },
    Interrupted {
        last: Option<ToolCall>,
    },
    StoppedByUser,
    StoppedByShoherd,
}

/// セッションを始めたアプリ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    ClaudeCli,
    CodexCli,
    ChatGpt,
    T3Code,
    Orca,
    /// cmux のターミナルで動く CLI
    Cmux,
    /// Herdr の端末で動く CLI
    Herdr,
    AgyCli,
    /// Antigravity のデスクトップアプリ
    Antigravity,
    GrokCli,
    #[serde(rename = "opencode-cli")]
    OpenCodeCli,
    VsCode,
    Unknown,
}

impl Origin {
    /// 画面に出す名前。分からなければ `None`
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            Self::ClaudeCli => "Claude Code CLI",
            Self::CodexCli => "Codex CLI",
            Self::ChatGpt => "ChatGPT",
            Self::T3Code => "T3 Code",
            Self::Orca => "Orca",
            Self::Cmux => "cmux",
            Self::Herdr => "Herdr",
            Self::AgyCli => "agy",
            Self::Antigravity => "Antigravity",
            Self::GrokCli => "Grok CLI",
            Self::OpenCodeCli => "OpenCode",
            Self::VsCode => "VS Code",
            Self::Unknown => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProcessState {
    Alive,
    /// 1つのプロセスを複数のセッションで使っている。使用量は全体の値
    Shared,
    Ended,
    Unknown,
}

/// 利用者がセッションに付ける印の色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MarkColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

/// 「プロセスを終了する」を選べない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminateBlock {
    Ended,
    Shared,
    Unknown,
    Duplicated,
    /// ShoHerd 自身がそのセッションの中で動いている
    OwnAncestor,
    InProgress,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessView {
    pub state: ProcessState,
    pub pid: Option<u32>,
    pub children: usize,
    /// 1コアを100とした使用率
    pub cpu: Option<f32>,
    /// GPU 全体を100とした使用率。使っていないか、分からなければ 0
    pub gpu: f32,
    pub memory: Option<u64>,
    pub blocked: Option<TerminateBlock>,
}

/// 委譲した作業の進み具合。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delegation {
    pub parent_title: Option<String>,
    pub children_done: usize,
    pub children_total: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// `<ハーネス>:<セッション ID>`
    pub id: String,
    pub harness: Harness,
    pub session_id: String,
    pub origin: Origin,
    pub title: Option<String>,
    pub status: Status,
    pub summary: Summary,
    pub last_io: Millis,
    pub turn_started_at: Option<Millis>,
    /// 正常に終わった処理の終了時刻。画面と通知は、これで処理を見分ける
    pub finished_at: Option<Millis>,
    /// 処理の途中で、許可か答えを求めて止まった時刻。通知は、これで求めを見分ける
    pub asked_at: Option<Millis>,
    /// 終わった処理にかかった時間（ミリ秒）
    pub last_duration: Option<Millis>,
    pub context_tokens: Option<u64>,
    pub usage: Vec<UsageWindow>,
    pub cwd: Option<PathBuf>,
    pub worktree: Option<PathBuf>,
    /// リポジトリ名。別の作業ツリーでも同じ名前になる
    pub project: String,
    /// プロジェクトを選ばずに始めた。場所がないのは、読めなかったからではない
    pub has_no_project: bool,
    pub process: ProcessView,
    /// 端末の中で動いているプロセス。会話を動かすサーバーが別にあれば、`process` とは違う
    #[serde(skip)]
    pub screen: Option<u32>,
    /// 同じ作業ツリーを変更しているセッションの ID
    pub conflicts: Vec<String>,
    pub delegation: Option<Delegation>,
    pub excluded: bool,
    pub color: Option<MarkColor>,
    /// 完了したことを、まだ見ていないか
    pub unread: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub cores: usize,
    pub memory: u64,
    /// セッションごとの GPU の使用率が分かる OS か
    pub has_gpu: bool,
}

/// ある時点の一覧。画面と CLI は、これを表示するだけにする。
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub taken_at: Millis,
    /// 最初の読み取りが終わるまで `false`
    pub ready: bool,
    pub sessions: Vec<Session>,
    pub machine: Machine,
    /// 直近5分の、監視中のセッションの合計。古い順で、測っていなかった間は `None`
    pub recent: Vec<Option<Footprint>>,
}
