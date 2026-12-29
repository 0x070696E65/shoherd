//! 状態の判定。順番は docs/DESIGN.md の「状態の判定」の表と同じにする。

use crate::session::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    pub stalled: Millis,
    pub orphan: Millis,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            stalled: 10 * 60_000,
            orphan: 30_000,
        }
    }
}

/// 失敗の直後に自動で再開することがあるため、中断はこの時間だけ続いてから出す。
const INTERRUPTED_GRACE: Millis = 5_000;
/// ハーネスが入力を待っているのに処理の終わりが記録されていなければ、書き遅れを待ってから中断とする。
const IDLE_GRACE: Millis = 30_000;
/// 制限時間のあるツールは、時間切れの結果が返るまで少し待つ。
const TIMEOUT_GRACE: Millis = 60_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub status: Status,
    pub summary: Summary,
    /// 処理の途中で、許可か答えを求めて止まった時刻
    pub asked_at: Option<Millis>,
}

/// まだ処理が始まっていないセッションでは `None` を返す。
///
/// `awake_since` は、スリープからの復帰などで監視が途切れた後、再び始まった時刻。
pub fn judge(
    log: &LogFacts,
    process: &ProcessFacts,
    thresholds: Thresholds,
    awake_since: Millis,
    now: Millis,
) -> Option<Judged> {
    let turn = log.turn.as_ref()?;
    let ended = turn.ended.as_ref();
    let harness_ended = match process.liveness {
        Liveness::Ended { since } => Some(since),
        _ => None,
    };
    let done = |status, summary| {
        Some(Judged {
            status,
            summary,
            asked_at: None,
        })
    };

    let stopped_at = match ended {
        Some((at, TurnEnd::Interrupted)) => Some(*at),
        _ => harness_ended,
    };
    if !process.leftovers.is_empty() && stopped_at.is_some_and(|at| now - at >= thresholds.orphan) {
        return done(
            Status::Orphan,
            Summary::Orphan {
                leftovers: process.leftovers.clone(),
            },
        );
    }

    match ended {
        Some((_, TurnEnd::Limited { kind, resets_at })) => {
            return done(
                Status::Limited,
                Summary::Limited {
                    limit: *kind,
                    resets_at: *resets_at,
                },
            );
        }
        Some((_, TurnEnd::Interrupted)) => {
            return done(Status::Stopped, Summary::StoppedByUser);
        }
        Some((at, TurnEnd::Normal)) => {
            // 応答が終わっていても、裏で動くエージェントが許可を求めることがある。
            if let Some(Activity::Asking { since }) = process.activity {
                return Some(Judged {
                    status: Status::Waiting,
                    asked_at: Some(since.unwrap_or(*at)),
                    ..finished(log)
                });
            }
            let agents = log.background_agents.len();
            let waiting_for_agents = agents > 0
                && process.liveness == Liveness::Alive
                && now - log.last_io.max(awake_since) < thresholds.stalled;
            if waiting_for_agents {
                return done(Status::Running, Summary::BackgroundAgents { count: agents });
            }
            return Some(finished(log));
        }
        Some((at, TurnEnd::Failed)) if now - at >= INTERRUPTED_GRACE => {
            return done(Status::Interrupted, interrupted(log));
        }
        Some((_, TurnEnd::Failed)) => return done(Status::Running, running(log)),
        None => {}
    }

    if harness_ended.is_some_and(|since| now - since >= INTERRUPTED_GRACE) {
        return done(Status::Interrupted, interrupted(log));
    }

    let is_idle = process.activity == Some(Activity::Idle);
    if let Some((summary, asked_at)) = asking(log, process).filter(|_| !is_idle) {
        return Some(Judged {
            status: Status::Waiting,
            summary,
            asked_at: Some(asked_at),
        });
    }

    // 処理の途中で終わった会話を、再開しただけで何も送っていないとき。
    let quiet_for = now - log.last_io.max(awake_since);
    if is_idle && quiet_for >= IDLE_GRACE {
        return done(Status::Interrupted, interrupted(log));
    }

    if log.compacting {
        return done(Status::Compacting, Summary::Compacting);
    }

    let allowed = log
        .pending
        .iter()
        .filter_map(|tool| tool.timeout)
        .map(|timeout| timeout + TIMEOUT_GRACE)
        .fold(thresholds.stalled, Millis::max);
    if quiet_for >= allowed {
        return done(
            Status::Stalled,
            Summary::NoOutput {
                call: log.last_tool.clone(),
                since: log.last_io,
            },
        );
    }

    done(Status::Running, running(log))
}

/// 処理の途中で、許可か答えを待っていれば、その内容と始まった時刻。
fn asking(log: &LogFacts, process: &ProcessFacts) -> Option<(Summary, Millis)> {
    let question = log
        .pending
        .iter()
        .find_map(|tool| Some((tool, tool.question.clone()?)));
    if let Some((tool, text)) = question {
        let summary = Summary::Question { text };
        return Some((summary, tool.started_at));
    }
    let Some(Activity::Asking { since }) = process.activity else {
        return None;
    };
    // 求めた時刻が書かれないハーネスでは、ツールを呼んだ時刻で見分ける。
    let tool = log.pending.last();
    let asked_at = since.or(tool.map(|tool| tool.started_at));
    let call = tool.map(|tool| tool.call.clone());
    let summary = call.map_or_else(|| running(log), |call| Summary::Tool { call });
    Some((summary, asked_at.unwrap_or(log.last_io)))
}

fn running(log: &LogFacts) -> Summary {
    // 同時に呼んだツールは、後のものが先に終わることがある。
    let working = log.pending.last().map(|tool| &tool.call);
    if let Some(call) = working.or(log.last_tool.as_ref()) {
        return Summary::Tool { call: call.clone() };
    }
    first_line(log.last_text.as_deref()).unwrap_or(Summary::Thinking)
}

fn first_line(text: Option<&str>) -> Option<Summary> {
    let text = crate::display_line(text?)?;
    Some(Summary::Text { text })
}

fn interrupted(log: &LogFacts) -> Summary {
    Summary::Interrupted {
        last: log.last_tool.clone(),
    }
}

fn finished(log: &LogFacts) -> Judged {
    let Some(text) = log.last_text.as_deref() else {
        return Judged {
            status: Status::Completed,
            summary: Summary::None,
            asked_at: None,
        };
    };

    let plain = crate::plain_text(text);
    let last_line = plain.lines().rev().find(|line| !line.trim().is_empty());
    if let Some(question) = last_line
        .map(str::trim)
        .filter(|line| line.ends_with(['?', '？']))
    {
        return Judged {
            status: Status::Waiting,
            summary: Summary::Question {
                text: crate::text::last_sentence(question).to_owned(),
            },
            asked_at: None,
        };
    }

    Judged {
        status: Status::Completed,
        summary: first_line(Some(text)).unwrap_or(Summary::None),
        asked_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Millis = 100 * 60_000;

    fn log(ended: Option<(Millis, TurnEnd)>) -> LogFacts {
        LogFacts {
            turn: Some(Turn {
                started_at: Some(0),
                ended,
            }),
            last_io: NOW,
            ..LogFacts::default()
        }
    }

    fn pending(timeout: Option<Millis>) -> PendingTool {
        PendingTool {
            id: "t1".into(),
            call: ToolCall {
                name: "Bash".into(),
                detail: Some("pnpm test".into()),
            },
            started_at: 0,
            timeout,
            question: None,
            needs_approval: false,
        }
    }

    fn alive() -> ProcessFacts {
        ProcessFacts {
            liveness: Liveness::Alive,
            ..ProcessFacts::default()
        }
    }

    fn status(log: &LogFacts, process: &ProcessFacts) -> Status {
        judge(log, process, Thresholds::default(), 0, NOW)
            .unwrap()
            .status
    }

    #[test]
    fn session_without_a_turn_is_not_listed() {
        let log = LogFacts::default();
        assert_eq!(judge(&log, &alive(), Thresholds::default(), 0, NOW), None);
    }

    #[test]
    fn ended_turns_follow_how_they_ended() {
        let at = NOW - 60_000;
        let cases = [
            (TurnEnd::Normal, Status::Completed),
            (TurnEnd::Interrupted, Status::Stopped),
            (TurnEnd::Failed, Status::Interrupted),
            (
                TurnEnd::Limited {
                    kind: LimitKind::Usage,
                    resets_at: None,
                },
                Status::Limited,
            ),
        ];
        for (end, expected) in cases {
            assert_eq!(status(&log(Some((at, end))), &alive()), expected);
        }
    }

    #[test]
    fn failure_is_shown_only_after_it_lasts() {
        let log = log(Some((NOW - 1_000, TurnEnd::Failed)));
        assert_eq!(status(&log, &alive()), Status::Running);
    }

    #[test]
    fn running_always_says_something() {
        let mut log = log(None);
        let summary = |log: &LogFacts| {
            let judged = judge(log, &alive(), Thresholds::default(), 0, NOW).unwrap();
            assert_eq!(judged.status, Status::Running);
            judged.summary
        };
        assert_eq!(summary(&log), Summary::Thinking);

        log.last_text = Some("---".into());
        assert_eq!(summary(&log), Summary::Thinking);

        log.last_text = Some("## 調べます。\n\nまずログを読みます。".into());
        let text = "調べます。".into();
        assert_eq!(summary(&log), Summary::Text { text });

        let call = pending(None).call;
        log.last_tool = Some(call.clone());
        assert_eq!(summary(&log), Summary::Tool { call });

        // 後に呼んで先に終わったものより、まだ動いているもの。
        let call = pending(None).call;
        log.pending = vec![pending(None)];
        log.last_tool = Some(ToolCall {
            name: "Read".into(),
            detail: None,
        });
        assert_eq!(summary(&log), Summary::Tool { call });
    }

    #[test]
    fn question_at_the_end_means_waiting() {
        let mut log = log(Some((NOW, TurnEnd::Normal)));
        log.last_text = Some("案を2つ用意しました。\n\nどちらで進めますか？".into());
        let judged = judge(&log, &alive(), Thresholds::default(), 0, NOW).unwrap();
        assert_eq!(judged.status, Status::Waiting);
        assert_eq!(
            judged.summary,
            Summary::Question {
                text: "どちらで進めますか？".into()
            }
        );
    }

    #[test]
    fn stalled_after_ten_minutes_without_io() {
        let mut log = log(None);
        log.last_io = NOW - 10 * 60_000 + 1;
        assert_eq!(status(&log, &alive()), Status::Running);
        log.last_io -= 1;
        assert_eq!(status(&log, &alive()), Status::Stalled);
    }

    #[test]
    fn declared_timeout_extends_the_stall_threshold() {
        let mut log = log(None);
        log.last_io = NOW - 15 * 60_000;
        log.pending = vec![pending(Some(20 * 60_000))];
        assert_eq!(status(&log, &alive()), Status::Running);
        log.last_io = NOW - 21 * 60_000;
        assert_eq!(status(&log, &alive()), Status::Stalled);
    }

    #[test]
    fn waking_from_sleep_restarts_the_stall_timer() {
        let mut log = log(None);
        log.last_io = 0;
        let judged = judge(&log, &alive(), Thresholds::default(), NOW - 60_000, NOW).unwrap();
        assert_eq!(judged.status, Status::Running);
    }

    #[test]
    fn unknown_process_never_means_interrupted() {
        let process = ProcessFacts::default();
        assert_eq!(status(&log(None), &process), Status::Running);
    }

    #[test]
    fn harness_exit_during_a_turn_is_interrupted() {
        let process = ProcessFacts {
            liveness: Liveness::Ended { since: NOW - 5_000 },
            ..ProcessFacts::default()
        };
        assert_eq!(status(&log(None), &process), Status::Interrupted);
    }

    #[test]
    fn leftovers_matter_only_after_a_stop() {
        let mut process = alive();
        process.leftovers = vec![Leftover {
            pid: 10,
            command: "node server.js".into(),
        }];
        // 開発サーバーを残して正常に終わるのは、普通の使い方。
        let normal = log(Some((NOW - 60_000, TurnEnd::Normal)));
        assert_eq!(status(&normal, &process), Status::Completed);

        let recent = log(Some((NOW - 29_000, TurnEnd::Interrupted)));
        assert_eq!(status(&recent, &process), Status::Stopped);
        let old = log(Some((NOW - 30_000, TurnEnd::Interrupted)));
        assert_eq!(status(&old, &process), Status::Orphan);
    }

    #[test]
    fn permission_wait_needs_a_status_from_the_harness() {
        let mut log = log(None);
        log.pending = vec![pending(None)];
        let mut process = alive();
        assert_eq!(status(&log, &process), Status::Running);
        let asked_at = |process: &ProcessFacts| {
            let judged = judge(&log, process, Thresholds::default(), 0, NOW).unwrap();
            assert_eq!(judged.status, Status::Waiting);
            judged.asked_at
        };
        process.activity = Some(Activity::Asking { since: None });
        assert_eq!(asked_at(&process), Some(0));
        process.activity = Some(Activity::Asking { since: Some(7) });
        assert_eq!(asked_at(&process), Some(7));
        // 途中で終わった会話を再開しただけなら、もう誰も許可を待っていない。
        process.activity = Some(Activity::Idle);
        assert_eq!(status(&log, &process), Status::Running);
    }

    #[test]
    fn a_background_agent_can_ask_after_the_turn_ended() {
        let mut log = log(Some((NOW - 60_000, TurnEnd::Normal)));
        log.background_agents.insert("a1".into(), 0);
        let mut process = alive();
        assert_eq!(status(&log, &process), Status::Running);
        process.activity = Some(Activity::Asking { since: Some(NOW) });
        let judged = judge(&log, &process, Thresholds::default(), 0, NOW).unwrap();
        assert_eq!(
            (judged.status, judged.asked_at),
            (Status::Waiting, Some(NOW))
        );
    }

    #[test]
    fn a_resumed_session_waiting_for_input_is_not_stalled() {
        let mut log = log(None);
        let mut process = alive();
        process.activity = Some(Activity::Idle);
        assert_eq!(status(&log, &process), Status::Running);
        log.last_io = NOW - 60 * 60_000;
        assert_eq!(status(&log, &process), Status::Interrupted);
        process.activity = Some(Activity::Busy);
        assert_eq!(status(&log, &process), Status::Stalled);
    }

    #[test]
    fn background_agents_keep_the_session_running_until_silent() {
        let mut log = log(Some((NOW - 60_000, TurnEnd::Normal)));
        log.background_agents.insert("a1".into(), 0);
        assert_eq!(status(&log, &alive()), Status::Running);
        log.last_io = NOW - 10 * 60_000;
        assert_eq!(status(&log, &alive()), Status::Completed);
    }

    #[test]
    fn compaction_is_shown_while_it_runs() {
        let mut log = log(None);
        log.compacting = true;
        assert_eq!(status(&log, &alive()), Status::Compacting);
    }
}
