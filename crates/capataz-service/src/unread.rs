//! 一覧に付ける「未確認」の点。完了したことを、元のツールか Capataz から見たら消す。
//!
//! 守る条件は specs/Unread.tla に書いてある。

use std::collections::HashMap;
use std::sync::Arc;

use capataz_core::{Millis, Origin, Session};

use crate::open::bundle_id;
use crate::service::{Service, lock};

/// ログと元のツールで、同じ完了の時刻がずれる幅。
const CLOCK_GAP: Millis = 3_000;

/// それぞれのアプリが、最後に手前にあった時刻。
#[derive(Debug, Default)]
pub(crate) struct Fronts {
    current: Option<String>,
    last: HashMap<String, Millis>,
}

impl Fronts {
    fn update(&mut self, front: Option<String>, now: Millis) {
        // 手前から外れたアプリも、今まで手前にあった。
        for app in [self.current.take(), front.clone()].into_iter().flatten() {
            self.last.insert(app, now);
        }
        self.current = front;
    }
}

impl Service {
    /// 手前のアプリを記録し、そこで見た完了の点を消す。手前のアプリを返す。
    pub(crate) fn notice_front(&self) -> Option<String> {
        let front = self.ports.desktop.frontmost_app();
        lock(&self.fronts).update(front.clone(), (self.ports.now)());
        let snapshot = self.snapshot();
        let unread = snapshot.sessions.iter().filter(|session| session.unread);
        let seen: Vec<_> = unread
            .filter(|session| self.was_seen_in_its_app(session))
            .collect();
        self.mark_seen(&seen);
        front
    }

    /// 終わった後に、元のツールで結果を見たか。
    pub(crate) fn was_seen_in_its_app(&self, session: &Session) -> bool {
        let Some((app, finished)) = bundle_id(session.origin).zip(session.finished_at) else {
            return false;
        };
        let fronted = lock(&self.fronts).last.get(app).copied();
        if fronted.is_none_or(|at| at < finished) {
            return false;
        }
        if session.origin != Origin::T3Code {
            return true;
        }
        // T3 Code だけは、どのスレッドをいつ見たかが分かる。
        let homes = self.homes();
        let visited = self.lock_monitor().t3_visited(&homes, &session.session_id);
        visited.is_some_and(|visited| visited + CLOCK_GAP >= finished)
    }

    /// 完了を確認済みにする。次の監視を待たずに、今の一覧にも反映する。
    pub(crate) fn mark_seen(&self, sessions: &[&Session]) {
        let seen: Vec<_> = sessions
            .iter()
            .filter_map(|session| Some((session.id.as_str(), session.finished_at?)))
            .collect();
        if seen.is_empty() {
            return;
        }
        // 監視の途中で書き換えると、古い記録で作った一覧に戻されてしまう。
        let _monitor = self.lock_monitor();
        let mut snapshot = lock(&self.snapshot);
        let listed = |id: &str| snapshot.sessions.iter().any(|session| session.id == id);
        // 保存できなければ点を残す。
        if self.lock_store().mark_seen(&seen, listed).is_err() {
            return;
        }
        for session in &mut Arc::make_mut(&mut snapshot).sessions {
            let finished = session.finished_at;
            if (seen.iter()).any(|(id, at)| *id == session.id && Some(*at) == finished) {
                session.unread = false;
            }
        }
    }
}
