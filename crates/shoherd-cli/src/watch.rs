//! `shoherd watch`

use std::error::Error;
use std::io::{self, IsTerminal, Write};
use std::thread;
use std::time::Duration;

use shoherd_adapters::{HarnessHomes, SystemProcesses};
use shoherd_core::{LimitKind, Millis, Session, Snapshot, Status, Summary, ToolCall};
use shoherd_service::{Monitor, Store, config_dir};

use crate::text::Text;

const INTERVAL: Duration = Duration::from_secs(2);

pub fn run(json: bool, once: bool) -> Result<(), Box<dyn Error>> {
    let config = config_dir()?;
    let mut monitor = Monitor::new(
        HarnessHomes::from_env()?,
        Box::<SystemProcesses>::default(),
        std::process::id(),
    );

    if once {
        // CPU 使用率は前回との差で求めるため、少し間をあけて2回調べる。
        monitor.tick(&Store::open_read_only(&config), now());
        thread::sleep(Duration::from_millis(500));
    }
    loop {
        // アプリで変えた設定と監視対象外を、毎回読み直して反映する。
        let store = Store::open_read_only(&config);
        let (snapshot, _) = monitor.tick(&store, now());
        let output = if json {
            serde_json::to_string(&snapshot)? + "\n"
        } else {
            render(&snapshot, Text::new(store.settings()))
        };

        let mut out = io::stdout().lock();
        if !json && !once && out.is_terminal() {
            // 画面を消して先頭から書き直す。
            write!(out, "\x1b[2J\x1b[H")?;
        }
        match out.write_all(output.as_bytes()).and_then(|()| out.flush()) {
            // `| head` などで読み手が閉じたら、静かに終わる。
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            result => result?,
        }
        drop(out);
        if once {
            return Ok(());
        }
        thread::sleep(INTERVAL);
    }
}

fn now() -> Millis {
    jiff::Timestamp::now().as_millisecond()
}

fn render(snapshot: &Snapshot, text: Text) -> String {
    let watched: Vec<_> = snapshot
        .sessions
        .iter()
        .filter(|session| !session.excluded)
        .collect();
    let warnings = watched.iter().filter(|session| is_warning(session)).count();
    let counts = [
        ("count", &*watched.len().to_string()),
        ("warnings", &warnings.to_string()),
    ];
    let mut output = text.fill("cli.summary", &counts) + "\n";
    for session in watched {
        output.push('\n');
        output.push_str(&render_session(session, snapshot.taken_at, text));
    }
    output
}

fn is_warning(session: &Session) -> bool {
    matches!(
        session.status,
        Status::Stalled | Status::Orphan | Status::Interrupted
    ) || !session.conflicts.is_empty()
}

fn render_session(session: &Session, now: Millis, text: Text) -> String {
    let time = match (session.turn_started_at, session.last_duration) {
        (Some(started_at), _) => {
            format!("{} {}", text.get("row.elapsed"), clock(now - started_at))
        }
        (None, Some(duration)) => format!("{} {}", text.get("row.previous"), clock(duration)),
        (None, None) => String::new(),
    };
    let usage = match (session.process.cpu, session.process.memory) {
        (Some(cpu), Some(memory)) => {
            let gpu = match session.process.gpu {
                used if used >= 1.0 => format!("  GPU {used:.0}%"),
                _ => String::new(),
            };
            format!(
                "CPU {cpu:.0}%{gpu}  {} {}",
                text.get("usage.memory"),
                size(memory)
            )
        }
        _ => String::new(),
    };
    let place = match session.project.as_str() {
        "" if session.has_no_project => text.get("row.noProject"),
        "" => text.get("row.noWorkspace"),
        project => project.to_owned(),
    };
    let title = session.title.clone();
    let mut lines = vec![
        format!(
            "{}  {}  {}",
            text.get(status_key(session.status)),
            place,
            title.unwrap_or_else(|| text.get("session.untitled"))
        ),
        format!("  {}", summary(&session.summary, now, text)),
        format!(
            "  {}",
            [session.harness.label(), &time, &usage]
                .join("  ")
                .trim_end()
        ),
    ];
    if !session.conflicts.is_empty() {
        let place = session
            .worktree
            .as_deref()
            .map_or_else(String::new, |path| path.display().to_string());
        lines.push(format!(
            "  {} | {}  {place}",
            text.get("status.conflict"),
            text.fill("row.conflict", &[("peers", &session.conflicts.join(", "))])
        ));
    }
    // 題やコマンドに含まれる制御文字で、端末を操作されないようにする。
    let lines: Vec<_> = lines
        .iter()
        .map(|line| line.replace(char::is_control, " "))
        .collect();
    lines.join("\n") + "\n"
}

fn status_key(status: Status) -> &'static str {
    match status {
        Status::Running => "status.running",
        Status::Compacting => "status.compacting",
        Status::Waiting => "status.waiting",
        Status::Stalled => "status.stalled",
        Status::Limited => "status.limited",
        Status::Orphan => "status.orphan",
        Status::Interrupted => "status.interrupted",
        Status::Stopped => "status.stopped",
        Status::Completed => "status.completed",
    }
}

fn summary(summary: &Summary, now: Millis, text: Text) -> String {
    let tool = |call: &ToolCall| match &call.detail {
        Some(detail) => format!("{}: {detail}", call.name),
        None => call.name.clone(),
    };
    match summary {
        Summary::None => String::new(),
        Summary::Tool { call } => tool(call),
        Summary::Text { text } | Summary::Question { text } => text.clone(),
        Summary::Thinking => text.get("summary.thinking"),
        Summary::Compacting => text.get("summary.compacting"),
        Summary::BackgroundAgents { count } => {
            text.fill("summary.agents", &[("count", &count.to_string())])
        }
        Summary::BackgroundTasks { count } => {
            text.fill("summary.tasks", &[("count", &count.to_string())])
        }
        Summary::NoOutput { call, since } => {
            let minutes = ((now - since) / 60_000).to_string();
            match call {
                Some(call) => text.fill(
                    "summary.noOutputAfter",
                    &[("minutes", &minutes), ("tool", &tool(call))],
                ),
                None => text.fill("summary.noOutput", &[("minutes", &minutes)]),
            }
        }
        Summary::Limited { limit, resets_at } => {
            let reason = text.get(match limit {
                LimitKind::Usage => "summary.limitUsage",
                LimitKind::Rate => "summary.limitRate",
                LimitKind::Context => "summary.limitContext",
                LimitKind::Unknown => "summary.limitUnknown",
            });
            match resets_at.and_then(local_time) {
                Some(time) => {
                    let reset = text.fill("summary.limitReset", &[("time", &time)]);
                    format!("{reason} | {reset}")
                }
                None => reason,
            }
        }
        Summary::Orphan { leftovers } => {
            let list: Vec<_> = leftovers
                .iter()
                .map(|left| format!("PID {} {}", left.pid, left.command))
                .collect();
            format!("{} | {}", text.get("summary.orphan"), list.join(", "))
        }
        Summary::Interrupted { last } => {
            let stopped = text.get("summary.interrupted");
            match last {
                Some(call) => {
                    let last = text.fill("summary.lastTool", &[("tool", &tool(call))]);
                    format!("{stopped} | {last}")
                }
                None => stopped,
            }
        }
        Summary::StoppedByUser => text.get("summary.stoppedByUser"),
        Summary::StoppedByShoherd => text.get("summary.stoppedByShoherd"),
    }
}

fn local_time(at: Millis) -> Option<String> {
    let time = jiff::Timestamp::from_millisecond(at).ok()?;
    let local = time.to_zoned_datetime(jiff::tz::TimeZone::system());
    Some(local.strftime("%m/%d %H:%M").to_string())
}

fn clock(duration: Millis) -> String {
    let seconds = duration.max(0) / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

fn size(bytes: u64) -> String {
    let mb = bytes / (1 << 20);
    if mb >= 1024 {
        format!("{}.{} GB", mb / 1024, mb % 1024 * 10 / 1024)
    } else {
        format!("{mb} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shoherd_core::{Harness, Leftover, Origin, ProcessState, ProcessView};

    fn session(status: Status, summary: Summary) -> Session {
        Session {
            id: "codex:a".into(),
            harness: Harness::Codex,
            session_id: "a".into(),
            origin: Origin::CodexCli,
            title: None,
            status,
            summary,
            last_io: 0,
            turn_started_at: None,
            finished_at: None,
            asked_at: None,
            last_duration: None,
            context_tokens: None,
            usage: Vec::new(),
            cwd: None,
            worktree: None,
            project: String::new(),
            has_no_project: false,
            process: ProcessView {
                state: ProcessState::Unknown,
                pid: None,
                children: 0,
                cpu: None,
                gpu: 0.0,
                memory: None,
                blocked: None,
            },
            conflicts: Vec::new(),
            delegation: None,
            excluded: false,
            color: None,
            unread: false,
        }
    }

    #[test]
    fn control_characters_never_reach_the_terminal() {
        let text = "a\u{9b}2Jb\r".into();
        let session = Session {
            title: Some("題\u{1b}]52;c;AAAA\u{7}".into()),
            worktree: Some("/w\n\u{1b}[2J".into()),
            conflicts: vec!["codex:b".into()],
            ..session(Status::Running, Summary::Text { text })
        };
        let output = render_session(&session, 0, Text("ja"));
        assert_eq!(output.lines().count(), 4);
        assert!(!output.replace('\n', "").contains(char::is_control));
    }

    #[test]
    fn every_line_is_written_in_the_chosen_language() {
        let call = || ToolCall {
            name: "Bash".into(),
            detail: Some("ls".into()),
        };
        let limited = |limit| Summary::Limited {
            limit,
            resets_at: Some(0),
        };
        let leftovers = vec![Leftover {
            pid: 1,
            command: "vite".into(),
        }];
        let mut sessions: Vec<_> = [
            (Status::Running, Summary::Thinking),
            (Status::Compacting, Summary::Compacting),
            (Status::Running, Summary::BackgroundAgents { count: 2 }),
            (Status::Running, Summary::BackgroundTasks { count: 2 }),
            (
                Status::Stalled,
                Summary::NoOutput {
                    call: Some(call()),
                    since: 0,
                },
            ),
            (
                Status::Stalled,
                Summary::NoOutput {
                    call: None,
                    since: 0,
                },
            ),
            (Status::Limited, limited(LimitKind::Usage)),
            (Status::Limited, limited(LimitKind::Rate)),
            (Status::Limited, limited(LimitKind::Context)),
            (Status::Limited, limited(LimitKind::Unknown)),
            (Status::Orphan, Summary::Orphan { leftovers }),
            (
                Status::Interrupted,
                Summary::Interrupted { last: Some(call()) },
            ),
            (Status::Stopped, Summary::StoppedByUser),
            (Status::Stopped, Summary::StoppedByShoherd),
            (Status::Completed, Summary::None),
            (Status::Waiting, Summary::None),
        ]
        .map(|(status, summary)| session(status, summary))
        .into();
        sessions[0].turn_started_at = Some(0);
        sessions[1].last_duration = Some(0);
        sessions[2].has_no_project = true;
        sessions[3].conflicts = vec!["codex:b".into()];
        sessions[4].process.cpu = Some(1.0);
        sessions[4].process.memory = Some(1 << 20);

        let show = |language| -> String {
            let show = |one| render_session(one, 660_000, Text(language));
            sessions.iter().map(show).collect()
        };
        for language in [
            "en", "ja", "ko", "fr", "pt", "it", "es", "zh-Hans", "zh-Hant",
        ] {
            let output = show(language);
            assert!(!output.contains(['{', '\u{200b}']), "{language}: {output}");
            for prefix in ["status.", "summary.", "row.", "session.", "usage."] {
                assert!(!output.contains(prefix), "{language}: {output}");
            }
            assert_eq!(language == "en", output.is_ascii(), "{language}: {output}");
        }
        assert!(show("en").contains("No output for 11 min after Bash: ls"));
    }
}
