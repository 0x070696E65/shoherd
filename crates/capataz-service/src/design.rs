//! 効果音とアイコンの設計図を、Claude Code か Codex に頼む。

use std::sync::{Mutex, MutexGuard, TryLockError};

use capataz_core::Harness;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::agent::AskError;
use crate::service::Service;

/// 説明文の長さの上限（文字数）
const MAX_REQUEST: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DesignError {
    /// 前に頼んだものを、まだ作っている
    Busy,
    Timeout,
    /// ツールが失敗した。ログインしていないか、上限に達しているなど
    Refused,
    /// 返事から作れない
    Unusable,
}

/// 同じ種類のものは、同時に1つだけ作る。
pub(crate) fn begin(creating: &Mutex<()>) -> Result<MutexGuard<'_, ()>, DesignError> {
    match creating.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(error)) => Ok(error.into_inner()),
        Err(TryLockError::WouldBlock) => Err(DesignError::Busy),
    }
}

impl Service {
    /// 設計を頼めるツール。agy には、道具を使わせず履歴も残さない呼び方がない。
    pub fn designers(&self) -> Vec<Harness> {
        let all = [Harness::ClaudeCode, Harness::Codex];
        all.into_iter()
            .filter(|harness| self.ports.agent.is_available(*harness))
            .collect()
    }

    /// `guide` に続けて、利用者の説明文を渡す。
    pub(crate) fn ask_design<T: DeserializeOwned>(
        &self,
        harness: Harness,
        guide: &str,
        request: &str,
        schema: &Value,
    ) -> Result<T, DesignError> {
        let request: String = request.trim().chars().take(MAX_REQUEST).collect();
        let prompt = format!("{guide}\n{request}\n");
        let answer = self.ports.agent.ask(harness, &prompt, schema);
        let answer = answer.map_err(|error| match error {
            AskError::Timeout => DesignError::Timeout,
            AskError::Failed => DesignError::Refused,
        })?;
        serde_json::from_value(answer).map_err(|_| DesignError::Unusable)
    }
}
