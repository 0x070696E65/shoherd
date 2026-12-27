//! 「プロセスを終了する」。仕様は specs/Terminate.tla

use std::collections::{HashMap, HashSet};
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use capataz_core::{TerminateBlock, mask};
use serde::Serialize;

use crate::monitor::Owned;
use crate::processes::ProcessId;
use crate::service::{Error, Service};

/// 終わったかを確かめる間隔。
const POLL: Duration = Duration::from_millis(200);

/// シグナルを送る処理。テストでは偽物に差し替え、本物は決して使わない。
pub trait Signals: Send + Sync {
    /// `force` なら SIGKILL、そうでなければ SIGTERM
    fn send(&self, pid: u32, force: bool) -> io::Result<()>;
}

pub struct SystemSignals;

#[cfg(unix)]
impl Signals for SystemSignals {
    fn send(&self, pid: u32, force: bool) -> io::Result<()> {
        use rustix::process::{Pid, Signal, kill_process};
        let pid = i32::try_from(pid).ok().filter(|pid| *pid > 1);
        let pid = pid
            .and_then(Pid::from_raw)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let signal = if force { Signal::KILL } else { Signal::TERM };
        Ok(kill_process(pid, signal)?)
    }
}

#[cfg(not(unix))]
impl Signals for SystemSignals {
    fn send(&self, _: u32, _: bool) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Target {
    pub pid: u32,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TerminateResult {
    /// 対象がすべて終わった
    Ended,
    /// 残っているものがあり、強制終了を選べる
    Remaining {
        targets: Vec<Target>,
        /// 権限がなく、シグナルを送れなかった数
        denied: usize,
    },
    /// 別のセッションに移ったなどで、終わったことを確かめられない
    Unconfirmed,
}

/// 強制終了まで続けて使う、今回の操作で対象にしたプロセス。
pub type Sent = HashMap<String, HashSet<ProcessId>>;

impl Service {
    /// 確認画面に出す対象。
    pub fn terminate_targets(&self, id: &str) -> Result<Vec<Target>, Error> {
        let owned = self.owned(id).ok_or(Error::NotFound)?;
        match owned.blocked {
            Some(reason) => Err(Error::Blocked(reason)),
            None => Ok(targets(&owned)),
        }
    }

    /// 対象を決め直してシグナルを送り、終わるのを待つ。
    pub fn terminate(&self, id: &str, force: bool) -> Result<TerminateResult, Error> {
        self.refuse_if_read_only()?;
        if !self.lock_monitor().begin_terminating(id) {
            return Err(Error::Blocked(TerminateBlock::InProgress));
        }
        let result = self.signal_and_wait(id, force);
        // 途中で失敗しても印を残さない。残ると、そのセッションの通知が止まり続ける。
        self.lock_monitor().end_terminating(id);
        self.reflect();
        result
    }

    fn signal_and_wait(&self, id: &str, force: bool) -> Result<TerminateResult, Error> {
        let owned = self.owned(id).ok_or(Error::NotFound)?;
        if let Some(reason) = owned.blocked {
            return Err(Error::Blocked(reason));
        }
        let mut sent = if force {
            self.lock_sent().remove(id).unwrap_or_default()
        } else {
            HashSet::new()
        };
        sent.extend(&owned.targets);

        let mut denied = 0;
        for target in owned.targets {
            // 前のシグナルで状況が変わるので、1件ごとに自分のものかを確かめ直す。
            let is_mine = self
                .owned(id)
                .is_some_and(|now| now.blocked.is_none() && now.targets.contains(&target));
            if is_mine {
                // 直前に終わっていれば失敗するが、結果は後の確認で分かる。
                let result = self.ports.signals.send(target.pid, force);
                denied += usize::from(
                    result.is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied),
                );
            }
        }

        let deadline = Instant::now() + self.ports.grace;
        loop {
            let left = self.owned(id);
            let is_gone = left.as_ref().is_some_and(|owned| owned.targets.is_empty());
            if is_gone || Instant::now() >= deadline {
                return Ok(self.settle(id, sent, left, denied));
            }
            thread::sleep(POLL.min(self.ports.grace));
        }
    }

    fn settle(
        &self,
        id: &str,
        sent: HashSet<ProcessId>,
        left: Option<Owned>,
        denied: usize,
    ) -> TerminateResult {
        let Some(owned) = left else {
            return TerminateResult::Unconfirmed;
        };
        if !owned.targets.is_empty() {
            let targets = targets(&owned);
            self.lock_sent().insert(id.to_owned(), sent);
            return TerminateResult::Remaining { targets, denied };
        }
        // ハーネスが別のセッションに移っても対象は空になるが、終わったわけではない。
        if sent
            .iter()
            .any(|target| target.find(&owned.table).is_some())
        {
            return TerminateResult::Unconfirmed;
        }
        // 印は表示のためだけのもの。保存できなくても、終了したことは変わらない。
        let _ = self.lock_store().mark_terminated(id, (self.ports.now)());
        TerminateResult::Ended
    }

    fn owned(&self, id: &str) -> Option<Owned> {
        let store = self.store();
        self.lock_monitor().owned(&store, id, (self.ports.now)())
    }
}

fn targets(owned: &Owned) -> Vec<Target> {
    owned
        .targets
        .iter()
        .filter_map(|target| target.find(&owned.table))
        .map(|process| Target {
            pid: process.pid,
            command: mask(&process.command()),
        })
        .collect()
}
