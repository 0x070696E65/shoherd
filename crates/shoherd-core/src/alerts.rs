//! 通知するかどうかの判定。同じ警告を繰り返さない。

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::session::{Millis, Session, Status};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AlertKind {
    Stalled,
    Orphan,
    Interrupted,
    Conflict,
    Completed,
    /// 許可か答えを待っているもの。効果音は鳴らさない
    Question,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub kind: AlertKind,
    pub session_id: String,
}

/// 新しく見つけたセッションでは、前回の監視からこの時間だけ前までに起きたことも通知する。
/// ログに書かれるのが、起きた時刻より少し遅れるため。
const WRITE_DELAY: Millis = 10_000;

/// その場で許可したものまで知らせないよう、求めがこの時間だけ続いてから知らせる。
const ASKED_GRACE: Millis = 5_000;

/// 守る条件は specs/Alerts.tla と specs/Asking.tla に書いてある。
#[derive(Debug, Default)]
pub struct AlertTracker {
    /// 前回までに当てはまっていた警告
    active: HashSet<(String, AlertKind)>,
    sent: HashMap<(String, AlertKind), Millis>,
    /// 最後に見た処理の終了時刻。監視の間に短い処理が始まって終わっても、見落とさない
    finished: HashMap<String, Option<Millis>>,
    /// 知らせた求めが始まった時刻。待っている間だけ覚える
    asked: HashMap<String, Millis>,
    updated_at: Option<Millis>,
}

impl AlertTracker {
    /// 監視を止める。止めている間に起きたことは、再開した後も知らせない。
    ///
    /// 警告した時刻は残す。残さないと、再開した後にすぐ同じ警告を繰り返す。
    pub fn pause(&mut self) {
        *self = Self {
            sent: std::mem::take(&mut self.sent),
            ..Self::default()
        };
    }

    /// 前回から新しく起きたことだけを返す。最初の呼び出しは基準として覚え、何も返さない。
    ///
    /// `muted` のセッションは前回のまま扱い、何も知らせない。
    pub fn update(
        &mut self,
        sessions: &[Session],
        muted: impl Fn(&str) -> bool,
        repeat_after: Millis,
        now: Millis,
    ) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let mut active = HashSet::new();
        let mut finished = HashMap::new();
        let mut asked = HashMap::new();

        for session in sessions {
            let id = &session.id;
            let known = self.finished.get(id).copied();
            let is_recent =
                |at: Millis| self.updated_at.is_some_and(|last| at >= last - WRITE_DELAY);
            // 設定を変えて一覧に出たものなど。今の状態を基準にして、前からの警告は知らせない。
            if known.is_none() && (muted(id) || !is_recent(session.last_io)) {
                finished.insert(id.clone(), session.finished_at);
                asked.extend(session.asked_at.map(|at| (id.clone(), at)));
                if !session.excluded {
                    active.extend(warnings(session).map(|kind| (id.clone(), kind)));
                }
                continue;
            }
            if muted(id) {
                finished.insert(id.clone(), known.flatten());
                asked.extend(session.asked_at.map(|at| (id.clone(), at)));
                let kept = self.active.iter().filter(|(owner, _)| owner == id);
                active.extend(kept.cloned());
                continue;
            }
            finished.insert(id.clone(), session.finished_at.or(known.flatten()));
            if session.excluded {
                asked.extend(session.asked_at.map(|at| (id.clone(), at)));
                continue;
            }

            if let Some(at) = session.asked_at {
                let is_new = self.asked.get(id) != Some(&at);
                if is_new && now - at >= ASKED_GRACE {
                    alerts.push(Alert {
                        kind: AlertKind::Question,
                        session_id: id.clone(),
                    });
                }
                if !is_new || now - at >= ASKED_GRACE {
                    asked.insert(id.clone(), at);
                }
            }

            for kind in warnings(session) {
                let key = (id.clone(), kind);
                let is_new = !self.active.contains(&key);
                let quiet = self
                    .sent
                    .get(&key)
                    .is_some_and(|at| now - at < repeat_after);
                if is_new && !quiet {
                    self.sent.insert(key.clone(), now);
                    alerts.push(Alert {
                        kind,
                        session_id: id.clone(),
                    });
                }
                active.insert(key);
            }

            let Some(at) = session.finished_at else {
                continue;
            };
            let is_new_end = known.map_or_else(|| is_recent(at), |seen| seen != Some(at));
            if is_new_end {
                alerts.push(Alert {
                    kind: if session.status == Status::Waiting {
                        AlertKind::Question
                    } else {
                        AlertKind::Completed
                    },
                    session_id: id.clone(),
                });
            }
        }

        // 見えなくなったセッションの記録は残さない。
        self.sent.retain(|_, at| now - *at < repeat_after);
        self.active = active;
        self.finished = finished;
        self.asked = asked;
        self.updated_at = Some(now);
        alerts
    }
}

fn warnings(session: &Session) -> impl Iterator<Item = AlertKind> {
    let status = match session.status {
        Status::Stalled => Some(AlertKind::Stalled),
        Status::Orphan => Some(AlertKind::Orphan),
        Status::Interrupted => Some(AlertKind::Interrupted),
        _ => None,
    };
    let conflict = (!session.conflicts.is_empty()).then_some(AlertKind::Conflict);
    status.into_iter().chain(conflict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Harness;
    use crate::session::*;

    const QUIET: Millis = 15 * 60_000;

    fn session(status: Status) -> Session {
        Session {
            id: "claude-code:a".into(),
            harness: Harness::ClaudeCode,
            session_id: "a".into(),
            origin: Origin::ClaudeCli,
            title: None,
            status,
            summary: Summary::None,
            last_io: 0,
            turn_started_at: Some(0),
            finished_at: (status == Status::Completed).then_some(1),
            asked_at: None,
            last_duration: (!status.is_processing()).then_some(1),
            context_tokens: None,
            usage: vec![],
            cwd: None,
            worktree: None,
            project: "app".into(),
            has_no_project: false,
            process: ProcessView {
                state: ProcessState::Alive,
                pid: None,
                children: 0,
                cpu: None,
                gpu: 0.0,
                memory: None,
                blocked: None,
            },
            screen: None,
            conflicts: vec![],
            delegation: None,
            excluded: false,
            color: None,
            unread: false,
        }
    }

    fn kinds(alerts: Vec<Alert>) -> Vec<AlertKind> {
        alerts.into_iter().map(|alert| alert.kind).collect()
    }

    #[test]
    fn a_muted_session_keeps_what_was_already_reported() {
        let mut tracker = AlertTracker::default();
        let mut stalled = session(Status::Stalled);
        stalled.id = "claude-code:b".into();
        let before = [session(Status::Running), stalled];
        let after = [session(Status::Completed), before[1].clone()];
        let _ = tracker.update(&[], |_| false, QUIET, 0);
        assert_eq!(
            kinds(tracker.update(&before, |_| false, QUIET, 10)),
            [AlertKind::Stalled]
        );
        assert!(
            tracker
                .update(&after, |_| true, QUIET, 20 + QUIET)
                .is_empty()
        );
        // 終わったことだけを知らせ、続いている警告は繰り返さない。
        assert_eq!(
            kinds(tracker.update(&after, |_| false, QUIET, 30 + QUIET)),
            [AlertKind::Completed]
        );
        assert!(
            tracker
                .update(&after, |_| true, QUIET, 40 + QUIET)
                .is_empty()
        );
        assert!(
            tracker
                .update(&after, |_| false, QUIET, 50 + QUIET)
                .is_empty()
        );
    }

    #[test]
    fn first_result_is_only_a_baseline() {
        let mut tracker = AlertTracker::default();
        assert!(
            tracker
                .update(&[session(Status::Stalled)], |_| false, QUIET, 0)
                .is_empty()
        );
        assert!(
            tracker
                .update(&[session(Status::Stalled)], |_| false, QUIET, 1)
                .is_empty()
        );
    }

    #[test]
    fn same_warning_is_not_repeated_within_the_interval() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        assert_eq!(
            kinds(tracker.update(&[session(Status::Stalled)], |_| false, QUIET, 1)),
            [AlertKind::Stalled]
        );
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 2);
        assert!(
            tracker
                .update(&[session(Status::Stalled)], |_| false, QUIET, 3)
                .is_empty()
        );
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 4);
        assert_eq!(
            kinds(tracker.update(&[session(Status::Stalled)], |_| false, QUIET, QUIET + 1)),
            [AlertKind::Stalled]
        );
    }

    /// specs/Alerts.broken-pause.cfg の場合。
    #[test]
    fn a_pause_does_not_shorten_the_interval() {
        let mut tracker = AlertTracker::default();
        let mut tell = |status, now| {
            let alerts = tracker.update(&[session(status)], |_| false, QUIET, now);
            if now == 1 {
                tracker.pause();
            }
            kinds(alerts)
        };
        assert!(tell(Status::Running, 0).is_empty());
        assert_eq!(tell(Status::Stalled, 1), [AlertKind::Stalled]);
        assert!(tell(Status::Running, 2).is_empty());
        assert!(tell(Status::Stalled, 3).is_empty());
        assert!(tell(Status::Running, 4).is_empty());
        assert_eq!(tell(Status::Stalled, QUIET + 1), [AlertKind::Stalled]);
    }

    #[test]
    fn completion_is_reported_once_per_turn() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        assert_eq!(
            kinds(tracker.update(&[session(Status::Completed)], |_| false, QUIET, 1)),
            [AlertKind::Completed]
        );
        assert!(
            tracker
                .update(&[session(Status::Completed)], |_| false, QUIET, 2)
                .is_empty()
        );
    }

    #[test]
    fn waiting_in_the_middle_of_a_turn_is_not_a_completion() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        let waiting = session(Status::Waiting);
        assert!(tracker.update(&[waiting], |_| false, QUIET, 1).is_empty());
        assert_eq!(
            kinds(tracker.update(&[session(Status::Completed)], |_| false, QUIET, 2)),
            [AlertKind::Completed]
        );
    }

    /// specs/Alerts.tla の CompletionNotMissed。監視の間に、次の処理が始まって終わった場合。
    #[test]
    fn a_turn_shorter_than_the_interval_is_still_reported() {
        let mut tracker = AlertTracker::default();
        let mut done = session(Status::Completed);
        assert!(
            tracker
                .update(std::slice::from_ref(&done), |_| false, QUIET, 10)
                .is_empty()
        );
        done.finished_at = Some(11);
        assert_eq!(
            kinds(tracker.update(std::slice::from_ref(&done), |_| false, QUIET, 12)),
            [AlertKind::Completed]
        );
        assert!(tracker.update(&[done], |_| false, QUIET, 13).is_empty());
    }

    #[test]
    fn a_question_at_the_end_is_reported_without_completion() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        let mut asked = session(Status::Waiting);
        asked.finished_at = Some(1);
        assert_eq!(
            kinds(tracker.update(&[asked], |_| false, QUIET, 2)),
            [AlertKind::Question]
        );
    }

    /// specs/Asking.tla の AskNotMissed、AskedAtMostOnce、NeverHasty。
    #[test]
    fn each_request_is_reported_once_if_it_is_not_answered_soon() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        let mut at = |asked_at: Option<Millis>, now| {
            let mut one = session(match asked_at {
                Some(_) => Status::Waiting,
                None => Status::Running,
            });
            one.asked_at = asked_at;
            kinds(tracker.update(&[one], |_| false, QUIET, now))
        };
        assert!(at(Some(1_000), 2_000).is_empty());
        assert_eq!(at(Some(1_000), 6_000), [AlertKind::Question]);
        assert!(at(Some(1_000), 60_000).is_empty());
        // 答えた直後に次の求めが来て、待っていなかった間を見ていない。
        assert_eq!(at(Some(61_000), 66_000), [AlertKind::Question]);
        assert!(at(None, 68_000).is_empty());
        // その場で答えたもの。
        assert!(at(Some(70_000), 71_000).is_empty());
        assert!(at(None, 80_000).is_empty());
    }

    /// specs/Asking.tla の BaseIsSilent。
    #[test]
    fn a_request_from_before_the_first_look_is_silent() {
        let mut tracker = AlertTracker::default();
        let mut asked = session(Status::Waiting);
        asked.asked_at = Some(1);
        for now in [10_000, 20_000] {
            let found = tracker.update(std::slice::from_ref(&asked), |_| false, QUIET, now);
            assert!(found.is_empty());
        }
    }

    #[test]
    fn old_results_are_silent_when_they_come_into_view() {
        let now = 1_000_000;
        let mut tracker = AlertTracker::default();
        tracker.update(&[], |_| false, QUIET, now);
        // 監視元を有効にしたときに、昔の完了をまとめて通知しない。
        assert!(
            tracker
                .update(&[session(Status::Completed)], |_| false, QUIET, now + 1)
                .is_empty()
        );

        let mut fresh = session(Status::Completed);
        fresh.id = "codex:new".into();
        (fresh.last_io, fresh.finished_at) = (now - 3_000, Some(now - 3_000));
        assert_eq!(
            kinds(tracker.update(&[fresh], |_| false, QUIET, now + 2)),
            [AlertKind::Completed]
        );
    }

    /// specs/Alerts.broken-appear.cfg の場合。
    #[test]
    fn old_warnings_are_silent_when_they_come_into_view() {
        let now = 1_000_000;
        let mut tracker = AlertTracker::default();
        let mut tell = |sessions: &[Session], muted: bool, at| {
            kinds(tracker.update(sessions, |_| muted, QUIET, now + at))
        };
        let mut old = session(Status::Interrupted);
        assert!(tell(&[], false, 0).is_empty());
        assert!(tell(std::slice::from_ref(&old), false, 1).is_empty());
        assert!(tell(std::slice::from_ref(&old), false, 2).is_empty());

        // 出たときに終了の処理中でも、同じ。
        assert!(tell(&[], false, 3).is_empty());
        old.last_io = now + 3;
        assert!(tell(std::slice::from_ref(&old), true, 4).is_empty());
        assert!(tell(std::slice::from_ref(&old), false, 5).is_empty());

        // 監視の間に始まって止まったものは、初めて見るときでも知らせる。
        assert!(tell(&[], false, 6).is_empty());
        old.last_io = now + 6;
        assert_eq!(tell(&[old], false, 7), [AlertKind::Interrupted]);
    }

    #[test]
    fn work_finished_while_excluded_stays_silent() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        let mut done = session(Status::Completed);
        done.excluded = true;
        assert!(
            tracker
                .update(std::slice::from_ref(&done), |_| false, QUIET, 1)
                .is_empty()
        );
        done.excluded = false;
        assert!(tracker.update(&[done], |_| false, QUIET, 2).is_empty());
    }

    #[test]
    fn stops_and_excluded_sessions_are_silent() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        assert!(
            tracker
                .update(&[session(Status::Stopped)], |_| false, QUIET, 1)
                .is_empty()
        );

        let mut excluded = session(Status::Stalled);
        excluded.excluded = true;
        assert!(tracker.update(&[excluded], |_| false, QUIET, 2).is_empty());
    }

    #[test]
    fn conflict_is_reported_alongside_the_status() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], |_| false, QUIET, 0);
        let mut conflicted = session(Status::Stalled);
        conflicted.conflicts = vec!["codex:b".into()];
        assert_eq!(
            kinds(tracker.update(&[conflicted], |_| false, QUIET, 1)),
            [AlertKind::Stalled, AlertKind::Conflict]
        );
    }
}
