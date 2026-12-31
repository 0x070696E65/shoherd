//! セッションの一覧と詳細、開く、監視から外す、色を付ける。

use std::path::Path;

use clap::Args;
use serde_json::json;
use shoherd_core::{Harness, MarkColor, Millis, Session, Status};
use shoherd_service::{Error, OpenWith};

use crate::app::{App, Failure, Outcome, Reply, json, select, short_ids};
use crate::args;
use crate::text::{date, joined, line, tokens};
use crate::watch::{header, render_session};

#[derive(Args)]
pub struct List {
    /// Only sessions in this state (can be repeated)
    #[arg(long, value_parser = args::one_of::<Status>())]
    pub status: Vec<Status>,
    /// Only sessions of this tool
    #[arg(long, value_parser = args::one_of::<Harness>())]
    pub tool: Option<Harness>,
    /// Only sessions whose folder contains this text
    #[arg(long)]
    pub project: Option<String>,
    /// Only sessions active within this time (30m, 24h, 7d)
    #[arg(long, value_parser = args::span)]
    pub since: Option<Millis>,
    /// Show at most this many
    #[arg(long)]
    pub limit: Option<usize>,
    /// Include sessions that are not watched
    #[arg(long)]
    pub all: bool,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

impl List {
    pub fn accepts(&self, session: &Session, now: Millis) -> bool {
        let is_in = |project: &String| {
            let cwd = session.cwd.as_deref().map(Path::to_string_lossy);
            session.project.contains(project) || cwd.is_some_and(|cwd| cwd.contains(project))
        };
        (self.all || !session.excluded)
            && (self.status.is_empty() || self.status.contains(&session.status))
            && self.tool.is_none_or(|tool| tool == session.harness)
            && self.project.as_ref().is_none_or(is_in)
            && self
                .since
                .is_none_or(|since| session.last_io >= now - since)
    }
}

pub fn list(app: &App, wanted: &List) -> Outcome {
    app.measure();
    let snapshot = app.api.snapshot();
    // 並べた ID で、ほかのコマンドからも1つに決まるようにする。
    let short = short_ids(snapshot.sessions.iter().map(|session| session.id.as_str()));
    let sessions = snapshot.sessions.iter();
    let mut sessions: Vec<_> = sessions
        .filter(|one| wanted.accepts(one, app.now))
        .collect();
    let count = sessions.len();
    let header = header(sessions.iter().copied(), app.text);
    sessions.truncate(wanted.limit.unwrap_or(usize::MAX));
    if wanted.json {
        return json(&json!({
            "takenAt": snapshot.taken_at,
            "sessions": sessions,
            "count": count,
        }));
    }
    let mut body = header + "\n";
    for session in &sessions {
        body += "\n";
        body += &render_session(session, snapshot.taken_at, app.text);
        let excluded = session.excluded.then(|| app.text.get("status.excluded"));
        let id = line(short[session.id.as_str()]);
        body += &format!("  {}\n", joined(&[&id, &excluded.unwrap_or_default()]));
    }
    let note = app.rest(count - sessions.len());
    Ok(Reply { body, note })
}

pub fn show(app: &App, id: &str, as_json: bool) -> Outcome {
    app.measure();
    let session = app.session(id)?;
    if as_json {
        return json(&session);
    }
    let mut body = render_session(&session, app.now, app.text);
    let mut add = |name: String, value: &str| {
        if !value.is_empty() {
            body += &format!("  {name}: {}\n", line(value));
        }
    };
    add(app.text.get("open.sessionId"), &session.id);
    add(
        app.text.get("cli.app"),
        session.origin.label().unwrap_or_default(),
    );
    let cwd = session.cwd.as_deref().map(|cwd| app.path(cwd));
    add(app.text.get("cli.folder"), &cwd.unwrap_or_default());
    if let Some(pid) = session.process.pid {
        let children = match session.process.children {
            0 => String::new(),
            count => format!(" (+{count})"),
        };
        add("PID".into(), &format!("{pid}{children}"));
    }
    if let Some(count) = session.context_tokens {
        add(app.text.get("detail.context"), &tokens(count));
    }
    add(
        app.text.get("cli.lastActive"),
        &date(session.last_io, app.now),
    );
    if let Some(color) = session.color {
        add(app.text.get("color.label"), &color_name(app, Some(color)));
    }
    if session.excluded {
        body += &format!("  {}\n", app.text.get("status.excluded"));
    }
    Ok(body.into())
}

fn color_name(app: &App, color: Option<MarkColor>) -> String {
    app.text.get(match color {
        None => "color.none",
        Some(MarkColor::Red) => "color.red",
        Some(MarkColor::Orange) => "color.orange",
        Some(MarkColor::Yellow) => "color.yellow",
        Some(MarkColor::Green) => "color.green",
        Some(MarkColor::Blue) => "color.blue",
        Some(MarkColor::Purple) => "color.purple",
        Some(MarkColor::Gray) => "color.gray",
    })
}

/// 元のツールか、作業フォルダを開く。
pub fn open(app: &App, id: &str, with: Option<OpenWith>, as_json: bool) -> Outcome {
    app.api.refresh();
    let session = app.session(id)?;
    if !has_screen() {
        return Err(by_hand(app, &session, "no-display", "cli.noDisplay"));
    }
    let opened = match with {
        Some(with) => app.api.open_workspace(&session.id, with),
        None => app.api.open_session(&session.id),
    };
    match opened {
        Ok(()) if as_json => json(&json!({ "id": session.id })),
        Ok(()) => Ok(String::new().into()),
        Err(Error::NotFound) if with.is_none() => {
            Err(by_hand(app, &session, "not-found", "open.unknownTitle"))
        }
        Err(error) => Err(app.failure(&error)),
    }
}

/// 代わりに開いてもらうための、場所とコマンド。
fn by_hand(app: &App, session: &Session, code: &'static str, reason: &str) -> Failure {
    let mut message = app.text.get(reason);
    let mut add = |key: &str, value: &str| {
        message += &format!("\n  {}: {}", app.text.get(key), line(value));
    };
    add("open.sessionId", &session.session_id);
    if let Some(cwd) = &session.cwd {
        add("cli.folder", &app.path(cwd));
    }
    if let Some((_, command)) = app.api.resume_command(&session.id) {
        add("cli.resume", &command.join(" "));
    }
    Failure::new(code, message)
}

/// 何かを開ける画面があるか。
fn has_screen() -> bool {
    let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    cfg!(target_os = "macos") || is_set("DISPLAY") || is_set("WAYLAND_DISPLAY")
}

pub fn exclude(app: &App, given: &[String], excluded: bool, as_json: bool) -> Outcome {
    app.api.refresh();
    // 一覧に出なくなった古いセッションも、戻せるようにする。
    let known = if excluded {
        Vec::new()
    } else {
        app.api.excluded()
    };
    let ids = given.iter().map(
        |given| match select(known.iter().map(String::as_str), given) {
            Ok(id) => Ok(id.to_owned()),
            Err(_) => Ok(app.session(given)?.id),
        },
    );
    let ids = ids.collect::<Result<Vec<_>, Failure>>()?;
    let changed = app.api.set_excluded(&ids, excluded);
    changed.map_err(|error| app.failure(&error))?;
    if as_json {
        return json(&json!({ "ids": ids, "excluded": excluded }));
    }
    let done = match (excluded, ids.len()) {
        (true, 1) => app.text.get("exclude.done"),
        (false, 1) => app.text.get("exclude.undone"),
        (true, count) => (app.text).fill("exclude.doneMany", &[("count", &count.to_string())]),
        (false, count) => (app.text).fill("exclude.undoneMany", &[("count", &count.to_string())]),
    };
    Ok((done + "\n").into())
}

pub fn label(app: &App, id: &str, color: Option<MarkColor>, as_json: bool) -> Outcome {
    app.api.refresh();
    let session = app.session(id)?;
    let changed = app.api.set_color(&session.id, color);
    changed.map_err(|error| app.failure(&error))?;
    if as_json {
        return json(&json!({ "id": session.id, "color": color }));
    }
    let (label, name) = (app.text.get("color.label"), color_name(app, color));
    Ok(format!("{label}: {name}\n").into())
}
