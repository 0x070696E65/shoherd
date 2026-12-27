//! `shoherd watch`

use std::error::Error;
use std::io::{self, IsTerminal, Write};
use std::thread;
use std::time::Duration;

use shoherd_adapters::{HarnessHomes, SystemProcesses};
use shoherd_core::{LimitKind, Millis, Session, Snapshot, Status, Summary, ToolCall};
use shoherd_service::{Monitor, Store, config_dir};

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
        let text = if json {
            serde_json::to_string(&snapshot)? + "\n"
        } else {
            render(&snapshot)
        };

        let mut out = io::stdout().lock();
        if !json && !once && out.is_terminal() {
            // 画面を消して先頭から書き直す。
            write!(out, "\x1b[2J\x1b[H")?;
        }
        match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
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

fn render(snapshot: &Snapshot) -> String {
    let watched: Vec<_> = snapshot
        .sessions
        .iter()
        .filter(|session| !session.excluded)
        .collect();
    let warnings = watched.iter().filter(|session| is_warning(session)).count();
    let mut text = format!("監視中 {} 件 | 警告 {warnings} 件\n", watched.len());
    for session in watched {
        text.push('\n');
        text.push_str(&render_session(session, snapshot.taken_at));
    }
    text
}

fn is_warning(session: &Session) -> bool {
    matches!(
        session.status,
        Status::Stalled | Status::Orphan | Status::Interrupted
    ) || !session.conflicts.is_empty()
}

fn render_session(session: &Session, now: Millis) -> String {
    let time = match (session.turn_started_at, session.last_duration) {
        (Some(started_at), _) => format!("経過 {}", clock(now - started_at)),
        (None, Some(duration)) => format!("前回 {}", clock(duration)),
        (None, None) => String::new(),
    };
    let usage = match (session.process.cpu, session.process.memory) {
        (Some(cpu), Some(memory)) => format!("CPU {cpu:.0}%  メモリ {}", size(memory)),
        _ => String::new(),
    };
    let place = match session.project.as_str() {
        "" if session.has_no_project => "プロジェクトなし",
        "" => "（場所不明）",
        project => project,
    };
    let mut lines = vec![
        format!(
            "{}  {}  {}",
            status_label(session.status),
            place,
            session.title.as_deref().unwrap_or("（題なし）")
        ),
        format!("  {}", summary(&session.summary, now)),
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
            "  衝突警告: {} と同じ作業ツリーを変更中  {place}",
            session.conflicts.join("、")
        ));
    }
    // 題やコマンドに含まれる制御文字で、端末を操作されないようにする。
    let lines: Vec<_> = lines
        .iter()
        .map(|line| line.replace(char::is_control, " "))
        .collect();
    lines.join("\n") + "\n"
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Running => "進行中",
        Status::Compacting => "コンテキスト圧縮",
        Status::Waiting => "入力待ち",
        Status::Stalled => "応答なし",
        Status::Limited => "制限中",
        Status::Orphan => "プロセス残留",
        Status::Interrupted => "中断",
        Status::Stopped => "停止",
        Status::Completed => "完了",
    }
}

fn summary(summary: &Summary, now: Millis) -> String {
    let tool = |call: &ToolCall| match &call.detail {
        Some(detail) => format!("{}: {detail}", call.name),
        None => call.name.clone(),
    };
    match summary {
        Summary::None => String::new(),
        Summary::Tool { call } => tool(call),
        Summary::Text { text } | Summary::Question { text } => text.clone(),
        Summary::Compacting => "会話履歴を圧縮中".into(),
        Summary::BackgroundAgents { count } => {
            format!("バックグラウンドのエージェント {count} 件を待っています")
        }
        Summary::BackgroundTasks { count } => {
            format!("裏で動く処理 {count} 件の結果を待っています")
        }
        Summary::NoOutput { call, since } => {
            let minutes = (now - since) / 60_000;
            match call {
                Some(call) => format!("{} の実行後 {minutes}分間出力なし", tool(call)),
                None => format!("{minutes}分間出力なし"),
            }
        }
        Summary::Limited { limit, resets_at } => {
            let reason = match limit {
                LimitKind::Usage => "利用上限に到達",
                LimitKind::Rate => "レート制限",
                LimitKind::Context => "コンテキストの上限に到達",
                LimitKind::Unknown => "利用制限",
            };
            match resets_at.and_then(local_time) {
                Some(time) => format!("{reason} | {time} にリセット予定"),
                None => reason.into(),
            }
        }
        Summary::Orphan { leftovers } => {
            let list: Vec<_> = leftovers
                .iter()
                .map(|left| format!("PID {} {}", left.pid, left.command))
                .collect();
            format!("終了後も子プロセスが残留 | {}", list.join("、"))
        }
        Summary::Interrupted { last } => match last {
            Some(call) => format!("中断後に再開なし | 最後: {}", tool(call)),
            None => "中断後に再開なし".into(),
        },
        Summary::StoppedByUser => "ユーザーの操作で停止".into(),
        Summary::StoppedByShoherd => "ShoHerd からプロセスを終了".into(),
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
    use shoherd_core::{Harness, Origin, ProcessState, ProcessView};

    #[test]
    fn control_characters_never_reach_the_terminal() {
        let session = Session {
            id: "codex:a".into(),
            harness: Harness::Codex,
            session_id: "a".into(),
            origin: Origin::CodexCli,
            title: Some("題\u{1b}]52;c;AAAA\u{7}".into()),
            status: Status::Running,
            summary: Summary::Text {
                text: "a\u{9b}2Jb\r".into(),
            },
            last_io: 0,
            turn_started_at: None,
            finished_at: None,
            last_duration: None,
            context_tokens: None,
            usage: Vec::new(),
            cwd: None,
            worktree: Some("/w\n\u{1b}[2J".into()),
            project: "p".into(),
            has_no_project: false,
            process: ProcessView {
                state: ProcessState::Unknown,
                pid: None,
                children: 0,
                cpu: None,
                memory: None,
                blocked: None,
            },
            conflicts: vec!["codex:b".into()],
            delegation: None,
            excluded: false,
            color: None,
            unread: false,
        };
        let text = render_session(&session, 0);
        assert_eq!(text.lines().count(), 4);
        assert!(!text.replace('\n', "").contains(char::is_control));
    }
}
