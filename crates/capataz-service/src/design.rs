//! 効果音とアイコンの設計図を、選んだツールとモデルに頼む。

use std::sync::{Mutex, MutexGuard, TryLockError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::agent::{AskError, Choice};
use crate::provider::Maker;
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
    /// `guide` に続けて、利用者の説明文を渡す。答えと、実際に答えたモデルを返す。
    pub(crate) fn ask_design<T: DeserializeOwned>(
        &self,
        maker: &Maker,
        guide: &str,
        request: &str,
        schema: &Value,
    ) -> Result<(T, Option<String>), DesignError> {
        let request: String = request.trim().chars().take(MAX_REQUEST).collect();
        let prompt = format!("{guide}\n{request}\n");
        let tool = self.tool_of(maker).ok_or(DesignError::Refused)?;
        let choice = Choice {
            model: maker.model.clone(),
            effort: maker.effort,
        };
        let answer = self.ports.agent.ask(&tool, &choice, &prompt, schema);
        let answer = answer.map_err(|error| match error {
            AskError::Timeout => DesignError::Timeout,
            AskError::Failed => DesignError::Refused,
        })?;
        let made = serde_json::from_value(answer.value).map_err(|_| DesignError::Unusable)?;
        Ok((made, answer.model))
    }
}
