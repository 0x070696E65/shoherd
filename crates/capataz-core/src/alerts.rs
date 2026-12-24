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
    /// 正常に終わり、最後が質問だったもの。効果音は鳴らさない
    Question,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub kind: AlertKind,
    pub session_id: String,
}

#[derive(Debug, Default)]
pub struct AlertTracker {
    /// 前回までに当てはまっていた警告
    active: HashSet<(String, AlertKind)>,
    sent: HashMap<(String, AlertKind), Millis>,
    /// 処理中だったセッション
    processing: HashSet<String>,
    started: bool,
}

impl AlertTracker {
    /// 前回から新しく起きたことだけを返す。最初の呼び出しは基準として覚え、何も返さない。
    pub fn update(
        &mut self,
        sessions: &[Session],
        repeat_after: Millis,
        now: Millis,
    ) -> Vec<Alert> {
        let mut active = HashSet::new();
        let mut alerts = Vec::new();

        for session in sessions.iter().filter(|session| !session.excluded) {
            for kind in warnings(session) {
                let key = (session.id.clone(), kind);
                let is_new = !self.active.contains(&key);
                let quiet = self
                    .sent
                    .get(&key)
                    .is_some_and(|at| now - at < repeat_after);
                if self.started && is_new && !quiet {
                    self.sent.insert(key.clone(), now);
                    alerts.push(Alert {
                        kind,
                        session_id: session.id.clone(),
                    });
                }
                active.insert(key);
            }

            let finished = match session.status {
                Status::Completed => Some(AlertKind::Completed),
                // 処理の途中で答えを待つ場合は、処理の開始時刻が残っていて所要時間がない。
                Status::Waiting if session.last_duration.is_some() => Some(AlertKind::Question),
                _ => None,
            };
            if let Some(kind) = finished
                && self.processing.contains(&session.id)
            {
                alerts.push(Alert {
                    kind,
                    session_id: session.id.clone(),
                });
            }
        }

        // 見えなくなったセッションの記録は残さない。
        self.sent.retain(|_, at| now - *at < repeat_after);
        self.active = active;
        self.processing = sessions
            .iter()
            .filter(|session| !session.excluded && is_unfinished(session))
            .map(|session| session.id.clone())
            .collect();
        self.started = true;
        alerts
    }
}

fn is_unfinished(session: &Session) -> bool {
    session.status.is_processing()
        || (session.status == Status::Waiting && session.last_duration.is_none())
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
            last_duration: (!status.is_processing()).then_some(1),
            context_tokens: None,
            usage: vec![],
            cwd: None,
            worktree: None,
            project: "app".into(),
            process: ProcessView {
                state: ProcessState::Alive,
                pid: None,
                children: 0,
                cpu: None,
                memory: None,
                blocked: None,
            },
            conflicts: vec![],
            delegation: None,
            excluded: false,
        }
    }

    fn kinds(alerts: Vec<Alert>) -> Vec<AlertKind> {
        alerts.into_iter().map(|alert| alert.kind).collect()
    }

    #[test]
    fn first_result_is_only_a_baseline() {
        let mut tracker = AlertTracker::default();
        assert!(
            tracker
                .update(&[session(Status::Stalled)], QUIET, 0)
                .is_empty()
        );
        assert!(
            tracker
                .update(&[session(Status::Stalled)], QUIET, 1)
                .is_empty()
        );
    }

    #[test]
    fn same_warning_is_not_repeated_within_the_interval() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], QUIET, 0);
        assert_eq!(
            kinds(tracker.update(&[session(Status::Stalled)], QUIET, 1)),
            [AlertKind::Stalled]
        );
        tracker.update(&[session(Status::Running)], QUIET, 2);
        assert!(
            tracker
                .update(&[session(Status::Stalled)], QUIET, 3)
                .is_empty()
        );
        tracker.update(&[session(Status::Running)], QUIET, 4);
        assert_eq!(
            kinds(tracker.update(&[session(Status::Stalled)], QUIET, QUIET + 1)),
            [AlertKind::Stalled]
        );
    }

    #[test]
    fn completion_is_reported_once_per_turn() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], QUIET, 0);
        assert_eq!(
            kinds(tracker.update(&[session(Status::Completed)], QUIET, 1)),
            [AlertKind::Completed]
        );
        assert!(
            tracker
                .update(&[session(Status::Completed)], QUIET, 2)
                .is_empty()
        );
    }

    #[test]
    fn waiting_in_the_middle_of_a_turn_is_not_a_completion() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], QUIET, 0);
        let mut waiting = session(Status::Waiting);
        waiting.last_duration = None;
        assert!(tracker.update(&[waiting], QUIET, 1).is_empty());
        assert_eq!(
            kinds(tracker.update(&[session(Status::Completed)], QUIET, 2)),
            [AlertKind::Completed]
        );
    }

    #[test]
    fn stops_and_excluded_sessions_are_silent() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], QUIET, 0);
        assert!(
            tracker
                .update(&[session(Status::Stopped)], QUIET, 1)
                .is_empty()
        );

        let mut excluded = session(Status::Stalled);
        excluded.excluded = true;
        assert!(tracker.update(&[excluded], QUIET, 2).is_empty());
    }

    #[test]
    fn conflict_is_reported_alongside_the_status() {
        let mut tracker = AlertTracker::default();
        tracker.update(&[session(Status::Running)], QUIET, 0);
        let mut conflicted = session(Status::Stalled);
        conflicted.conflicts = vec!["codex:b".into()];
        assert_eq!(
            kinds(tracker.update(&[conflicted], QUIET, 1)),
            [AlertKind::Stalled, AlertKind::Conflict]
        );
    }
}
