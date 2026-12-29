//! 各ツールの CLI に、使えるモデルを聞き、決まった形の答えを1回だけ頼む。
//!
//! ツールには何の操作も許さず、会話の履歴も残させない。

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use shoherd_core::Harness;

use crate::acp;
use crate::command::{find, prepare, run};
use crate::inspect::{Inspection, inspect};
use crate::login::{self, LoginRun};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskError {
    Timeout,
    Failed,
}

/// 動かすツール。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub harness: Harness,
    /// 利用者が指定したコマンド。`None` なら `PATH` から見つける
    pub command: Option<PathBuf>,
    /// データの場所。ふだんの場所なら `None`
    pub home: Option<PathBuf>,
}

/// 考える深さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    /// 各ツールでの名前。どのツールでも同じ。
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// 答えを待つ時間。
    fn limit(self) -> Duration {
        Duration::from_secs(if self <= Self::Medium { 180 } else { 600 })
    }
}

/// 使うモデル。`None` なら、ツールの標準のもの
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub model: Option<String>,
    pub effort: Option<Effort>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub value: Value,
    /// 実際に答えたモデルの ID
    pub model: Option<String>,
}

/// AI に頼む処理。テストでは決まった答えを返すものに差し替える。
pub trait Agent: Send + Sync {
    /// 設定で決めていないときに使うコマンド
    fn find(&self, harness: Harness) -> Option<PathBuf>;
    /// 版、ログインしているか、使えるモデルを調べる。コマンドがなければ `None`
    ///
    /// `is_used` でなければ、ログインしていないものとし、`tool` の場所では何も動かさない。
    fn inspect(&self, tool: &Tool, is_used: bool) -> Option<Inspection>;
    /// `schema` に合う JSON を返す。
    fn ask(
        &self,
        tool: &Tool,
        choice: &Choice,
        prompt: &str,
        schema: &Value,
    ) -> Result<Answer, AskError>;
    /// ブラウザでのログインを始める。コマンドがなければ `None`
    fn login(&self, tool: &Tool) -> Option<Box<dyn LoginRun>>;
    /// ログアウトし、できたかを返す。
    fn logout(&self, tool: &Tool) -> bool;
}

pub struct SystemAgent;

impl Agent for SystemAgent {
    fn find(&self, harness: Harness) -> Option<PathBuf> {
        find(harness)
    }

    fn inspect(&self, tool: &Tool, is_used: bool) -> Option<Inspection> {
        inspect(tool, is_used)
    }

    fn ask(
        &self,
        tool: &Tool,
        choice: &Choice,
        prompt: &str,
        schema: &Value,
    ) -> Result<Answer, AskError> {
        let limit = choice.effort.unwrap_or(Effort::Low).limit();
        match tool.harness {
            Harness::ClaudeCode => ask_claude(tool, choice, prompt, schema, limit),
            Harness::Codex => ask_codex(tool, choice, prompt, schema, limit),
            Harness::Agy => acp::ask(tool, choice, prompt, schema, limit),
            Harness::Grok | Harness::OpenCode => Err(AskError::Failed),
        }
    }

    fn login(&self, tool: &Tool) -> Option<Box<dyn LoginRun>> {
        login::start(tool)
    }

    fn logout(&self, tool: &Tool) -> bool {
        login::end(tool)
    }
}

fn ask_claude(
    tool: &Tool,
    choice: &Choice,
    prompt: &str,
    schema: &Value,
    limit: Duration,
) -> Result<Answer, AskError> {
    let mut command = prepare(tool).ok_or(AskError::Failed)?;
    let folder = Folder::new().map_err(|_| AskError::Failed)?;
    command
        .current_dir(&folder.0)
        .args(["--print", "--output-format", "json", "--json-schema"])
        .arg(schema.to_string())
        .args(["--tools", "", "--no-session-persistence"])
        .args(["--setting-sources", "", "--strict-mcp-config"])
        .arg("--disable-slash-commands");
    if let Some(model) = &choice.model {
        command.args(["--model", model]);
    }
    if let Some(effort) = choice.effort {
        command.args(["--effort", effort.name()]);
    }
    let output = run(command, prompt, limit)?;
    let mut answer: Value = serde_json::from_slice(&output).map_err(|_| AskError::Failed)?;
    Ok(Answer {
        model: main_model(&answer["modelUsage"]),
        value: answer["structured_output"].take(),
    })
}

/// いちばん多く書いたモデル。下調べなどに、小さいモデルも使うことがある。
fn main_model(usage: &Value) -> Option<String> {
    let models = usage.as_object()?.iter();
    let most = models.max_by_key(|(_, used)| used["outputTokens"].as_u64());
    most.map(|(model, _)| model.clone())
}

fn ask_codex(
    tool: &Tool,
    choice: &Choice,
    prompt: &str,
    schema: &Value,
    limit: Duration,
) -> Result<Answer, AskError> {
    let mut command = prepare(tool).ok_or(AskError::Failed)?;
    let folder = Folder::new().map_err(|_| AskError::Failed)?;
    let (form, answer) = (folder.0.join("schema.json"), folder.0.join("answer.json"));
    fs::write(&form, schema.to_string()).map_err(|_| AskError::Failed)?;
    command
        .current_dir(&folder.0)
        .args(["exec", "--ephemeral"])
        .args(["--ignore-user-config", "--ignore-rules"])
        .args(["--skip-git-repo-check", "--sandbox", "read-only"])
        .args(["--color", "never", "--output-schema"])
        .arg(form)
        .arg("--output-last-message")
        .arg(&answer);
    if let Some(model) = &choice.model {
        command.args(["--model", model]);
    }
    if let Some(effort) = choice.effort {
        let level = format!("model_reasoning_effort=\"{}\"", effort.name());
        command.args(["--config", &level]);
    }
    command.arg("-");
    run(command, prompt, limit)?;
    let answer = fs::read(answer).map_err(|_| AskError::Failed)?;
    Ok(Answer {
        value: serde_json::from_slice(&answer).map_err(|_| AskError::Failed)?,
        // 指定したモデルが使えなければ、別のモデルにせずに失敗する。
        model: choice.model.clone(),
    })
}

/// 使い終わったら消える、自分だけの空のフォルダ。
///
/// 作業中のプロジェクトの指示や設定を読ませないため、CLI はこの中で動かす。
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> io::Result<Self> {
        let path = env::temp_dir().join(temporary_name());
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // 中には自分で作った2つのファイルしかない。
        for name in ["schema.json", "answer.json"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

/// ほかと重ならない、一時ファイルの名前。
pub fn temporary_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| now.as_nanos());
    // 効果音とアイコンを同時に頼むと、時刻だけでは名前が重なることがある。
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("shoherd-{}-{nanos}-{count}", std::process::id())
}

#[cfg(test)]
mod tests {
    use std::thread;

    use serde_json::json;

    use super::*;

    #[test]
    fn working_folders_made_at_the_same_time_are_separate() {
        let make = || thread::spawn(|| (0..50).map(|_| Folder::new().unwrap()).collect::<Vec<_>>());
        let made = [make(), make(), make()].map(|one| one.join().unwrap());
        assert!(made.iter().flatten().all(|folder| folder.0.is_dir()));
    }

    #[test]
    fn the_working_folder_is_removed_after_use() {
        let folder = Folder::new().unwrap();
        let path = folder.0.clone();
        fs::write(path.join("schema.json"), "{}").unwrap();
        drop(folder);
        assert!(!path.exists());
    }

    #[test]
    fn the_model_that_wrote_the_answer_is_reported() {
        let usage = json!({
            "claude-haiku-5-5": {"outputTokens": 12},
            "claude-sonnet-5-6": {"outputTokens": 900},
        });
        assert_eq!(main_model(&usage), Some("claude-sonnet-5-6".into()));
        assert_eq!(main_model(&Value::Null), None);
    }
}
