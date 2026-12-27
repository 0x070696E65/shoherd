//! 新しい版を調べ、利用者が頼んだら入れ替えて開き直す。決まりは specs/Update.tla。
//!
//! 問い合わせるのは配布元だけで、会話、セッション、設定は送らない。

use std::sync::{Arc, Mutex};

use serde::Serialize;
use shoherd_core::Millis;

use crate::service::{Error, Service, lock};

/// 自動で調べる間隔と、調べられなかったときに待つ時間。
const EVERY: Millis = 24 * 60 * 60_000;
const RETRY: Millis = 60 * 60_000;

/// 配布元にある、今より新しい版。
pub trait Offer: Send + Sync {
    fn version(&self) -> &str;
    /// ダウンロードし、作者のものか確かめて入れ替える。`progress` には、受け取った割合（0〜100）を渡す
    fn install(&self, progress: &dyn Fn(u8)) -> Result<(), Error>;
}

/// アプリ自身の入れ替え。
pub trait Updater: Send + Sync {
    /// 動いている版
    fn version(&self) -> String;
    /// 自分を入れ替えられる形で動いているか。開発中の実行ファイルなどは入れ替えられない
    fn is_supported(&self) -> bool;
    /// 今より新しい版を調べる。
    fn check(&self) -> Result<Option<Arc<dyn Offer>>, Error>;
    /// アプリを終え、入れ替えた版で開き直す。
    fn restart(&self);
}

/// 画面に出す内容。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    pub version: String,
    pub is_supported: bool,
    /// 最後に調べ終えた時刻
    pub checked_at: Option<Millis>,
    /// 見つけた、新しい版
    pub offer: Option<String>,
    /// 入れ替えている間の、受け取った割合
    pub progress: Option<u8>,
}

#[derive(Default)]
pub(crate) struct Updates {
    state: Mutex<State>,
    /// 調べるのは同時に1つだけにする
    checking: Mutex<()>,
}

#[derive(Default)]
struct State {
    offer: Option<Arc<dyn Offer>>,
    progress: Option<u8>,
    /// 最後に調べ始めた時刻
    tried_at: Option<Millis>,
    checked_at: Option<Millis>,
}

impl State {
    fn is_due(&self, now: Millis) -> bool {
        let Some(at) = self.tried_at else {
            return true;
        };
        let was_checked = self.checked_at == self.tried_at;
        let wait = if was_checked { EVERY } else { RETRY };
        // 時計が戻されたときに、その分まで待ち続けない。
        !(at..at + wait).contains(&now)
    }
}

impl Service {
    pub fn update(&self) -> UpdateView {
        let state = lock(&self.updates.state);
        UpdateView {
            version: self.ports.updater.version(),
            is_supported: self.ports.updater.is_supported(),
            checked_at: state.checked_at,
            offer: state.offer.as_ref().map(|offer| offer.version().to_owned()),
            progress: state.progress,
        }
    }

    /// 自動で調べる時期が来たか。設定がオフなら来ない。
    pub fn is_update_check_due(&self) -> bool {
        self.settings().check_updates
            && self.ports.updater.is_supported()
            && lock(&self.updates.state).is_due((self.ports.now)())
    }

    /// 新しい版を調べ終わるまで待つ。
    pub fn check_update(&self) -> Result<UpdateView, Error> {
        if !self.ports.updater.is_supported() {
            return Err(Error::NotFound);
        }
        {
            let _checking = lock(&self.updates.checking);
            let now = (self.ports.now)();
            lock(&self.updates.state).tried_at = Some(now);
            let found = self.ports.updater.check()?;
            let mut state = lock(&self.updates.state);
            state.checked_at = Some(now);
            // 入れ替えている間は、画面に出している版を変えない。
            if state.progress.is_none() {
                state.offer = found;
            }
        }
        self.refresh_tray();
        Ok(self.update())
    }

    /// 見つけた版に入れ替え、開き直す。続けて頼まれても、1回だけ入れ替える。
    pub fn install_update(&self) -> Result<(), Error> {
        self.refuse_if_read_only()?;
        let offer = {
            let mut state = lock(&self.updates.state);
            if state.progress.is_some() {
                return Ok(());
            }
            let offer = state.offer.clone().ok_or(Error::NotFound)?;
            state.progress = Some(0);
            offer
        };
        self.refresh_tray();
        let result = offer.install(&|percent| {
            lock(&self.updates.state).progress = Some(percent.min(100));
        });
        if let Err(error) = result {
            // 版は覚えておき、もう一度頼めるようにする。
            lock(&self.updates.state).progress = None;
            self.refresh_tray();
            return Err(error);
        }
        // 覚えられなくても、入れ替えは済んでいる。開き直した後に、そのことを示せないだけ。
        let _ = (self.lock_store()).set_updated_from(Some(self.ports.updater.version()));
        self.ports.updater.restart();
        Ok(())
    }

    /// 更新して開き直した後なら、今の版を1回だけ返す。
    pub fn take_updated(&self) -> Option<String> {
        let mut store = self.lock_store();
        let before = store.updated_from()?.to_owned();
        let _ = store.set_updated_from(None);
        let version = self.ports.updater.version();
        (before != version).then_some(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_is_due_daily_and_sooner_after_a_failure() {
        let mut state = State::default();
        assert!(state.is_due(0));
        state.tried_at = Some(1000);
        assert!(!state.is_due(1000));
        assert!(!state.is_due(1000 + RETRY - 1));
        assert!(state.is_due(1000 + RETRY));
        state.checked_at = Some(1000);
        assert!(!state.is_due(1000 + RETRY));
        assert!(state.is_due(1000 + EVERY));
        // 次に調べられなかったら、また早めに調べ直す。
        state.tried_at = Some(1000 + EVERY);
        assert!(state.is_due(1000 + EVERY + RETRY));
        // 時計が戻された。
        assert!(state.is_due(999));
    }
}
