//! `shoherd network`。セッションの通信の一覧と、送受信の内容。

use clap::Args;
use serde_json::json;
use shoherd_core::{Action, ActionKind, Contents, Failure as ModelFailure, Piece, PieceKind};
use shoherd_service::{NetworkRow, NetworkView, Place};

use crate::app::{App, Failure, Outcome, Reply, json, select, short_ids};
use crate::args;
use crate::text::{block, date, joined, line, size, tokens};

/// 1度に出す行の数。
const LISTED: usize = 30;

#[derive(Args)]
pub struct Wanted {
    /// Session (its ID can be shortened)
    id: String,
    /// Only this kind of traffic
    #[arg(long, value_parser = args::one_of::<ActionKind>())]
    kind: Option<ActionKind>,
    /// Show at most this many
    #[arg(long, default_value_t = LISTED)]
    limit: usize,
    /// Show the rows older than this row
    #[arg(long, value_name = "ROW")]
    before: Option<String>,
    /// Show what was sent and received in this row
    #[arg(long, value_name = "ROW", conflicts_with_all = ["before", "limit", "kind"])]
    row: Option<String>,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

pub fn run(app: &App, wanted: &Wanted) -> Outcome {
    app.api.refresh();
    let session = app.session(&wanted.id)?;
    let view = app.api.network(&session.id, wanted.kind);
    let view = view.map_err(|error| app.failure(&error))?;
    if let Some(row) = &wanted.row {
        let row = &view.rows[find(app, &view, row)?];
        let contents = contents(app, &session.id, row)?;
        if wanted.json {
            return json(&json!({ "row": row, "contents": contents }));
        }
        return Ok(exchange(app, row, &contents).into());
    }
    let start = match &wanted.before {
        Some(row) => find(app, &view, row)? + 1,
        None => 0,
    };
    let shown: Vec<_> = view.rows.iter().skip(start).take(wanted.limit).collect();
    let rest = view.rows.len() - start - shown.len();
    if wanted.json {
        return json(&json!({
            "rows": shown,
            "more": rest > 0,
            "total": view.total,
            "counts": view.counts,
            "sent": view.sent,
            "received": view.received,
        }));
    }
    if view.rows.is_empty() {
        return Ok((app.text.get("network.empty") + "\n").into());
    }
    let short = short_ids(view.rows.iter().map(|row| row.exchange.id.as_str()));
    let total = view.total.to_string();
    let mut body = app.text.fill("network.total", &[("count", &total)]);
    if view.sent + view.received > 0 {
        body += &format!("  ↑ {}  ↓ {}", size(view.sent), size(view.received));
    }
    body += "\n";
    for row in &shown {
        let id = short[row.exchange.id.as_str()];
        body += &format!("\n{}\n  {}\n", describe(app, row), line(id));
    }
    let note = shown.last().filter(|_| rest > 0).map(|last| {
        let last = short[last.exchange.id.as_str()];
        let command = format!("shoherd network {} --before {last}", wanted.id);
        let values = [("count", &*rest.to_string()), ("command", &command)];
        app.text.fill("cli.earlier", &values)
    });
    Ok(Reply { body, note })
}

/// 縮めた ID の行の位置。
pub fn find(app: &App, view: &NetworkView, given: &str) -> Result<usize, Failure> {
    let ids = || view.rows.iter().map(|row| row.exchange.id.as_str());
    let id = select(ids(), given).map_err(|found| {
        let missing = app.text.fill("cli.noMatch", &[("name", given)]);
        app.unmatched(missing, given, &found)
    })?;
    Ok(ids().position(|one| one == id).unwrap_or_default())
}

fn describe(app: &App, row: &NetworkRow) -> String {
    let exchange = &row.exchange;
    let measured = exchange.measured.as_ref();
    let amount = measured.map(|one| format!("↑ {} ↓ {}", size(one.sent), size(one.received)));
    let took = exchange.duration.filter(|duration| *duration > 0);
    let took = took.map(|took| {
        let seconds = format!("{:.1}", took as f64 / 1000.0);
        app.text.fill("network.seconds", &[("count", &seconds)])
    });
    let what = line(&what(app, &exchange.action));
    let host = exchange.host.as_deref().map(line).unwrap_or_default();
    joined(&[
        &date(exchange.at, app.now),
        &what,
        &host,
        &amount.unwrap_or_default(),
        &took.unwrap_or_default(),
    ])
}

/// 何の通信か。言い方は画面と同じ。
pub fn what(app: &App, action: &Action) -> String {
    let text = app.text;
    let (name, about) = match action {
        Action::Model(call) => match &call.failure {
            Some(failure) => (failed(app, failure), String::new()),
            None => {
                let used = (call.input.zip(call.output))
                    .map(|(input, output)| format!("{} → {}", tokens(input), tokens(output)));
                let about = [call.model.clone(), used].into_iter().flatten();
                let about = about.collect::<Vec<_>>().join(" | ");
                (text.get("network.kind.model"), about)
            }
        },
        Action::Mcp { server, tool } => (tool.clone(), server.clone()),
        Action::Web {
            search,
            target,
            status,
        } => {
            let name = text.get(if *search {
                "network.search"
            } else {
                "network.fetch"
            });
            let failed = status.filter(|status| *status >= 400);
            let failed = failed.map(|status| format!(" {status}"));
            (name + &failed.unwrap_or_default(), target.clone())
        }
        Action::Command { command } => {
            let first = command.trim().lines().next();
            (first.unwrap_or_default().to_owned(), String::new())
        }
        Action::Other { process, telemetry } => {
            let name = if *telemetry {
                "network.telemetry"
            } else {
                "network.others"
            };
            (text.get(name), process.clone())
        }
    };
    if about.is_empty() {
        name
    } else {
        format!("{name} | {about}")
    }
}

fn failed(app: &App, failure: &ModelFailure) -> String {
    let reason = app.text.get(match (failure.status, &failure.code) {
        (Some(429), _) => "network.failure.limit",
        (Some(529 | 503), _) => "network.failure.busy",
        (Some(401 | 403), _) => "network.failure.auth",
        (Some(500..), _) => "network.failure.server",
        (None, Some(_)) => "network.failure.connection",
        _ => "network.failure.other",
    });
    let code = failure.status.map(|status| status.to_string());
    let code = code.or_else(|| failure.code.clone());
    match code {
        Some(code) => format!("{code} {reason}"),
        None => reason,
    }
}

pub fn contents(app: &App, session: &str, row: &NetworkRow) -> Result<Contents, Failure> {
    let place = Place {
        at: row.exchange.at,
        id: row.exchange.id.clone(),
    };
    let contents = app.api.network_contents(session, &place);
    contents.map_err(|error| app.failure(&error))
}

/// 1行の、送ったものと受け取ったもの。
pub fn exchange(app: &App, row: &NetworkRow, contents: &Contents) -> String {
    let mut body = describe(app, row) + "\n";
    let Contents { sent, received, .. } = contents;
    for (key, pieces) in [("network.sent", sent), ("network.received", received)] {
        body += &format!("\n── {}\n", app.text.get(key));
        if pieces.is_empty() {
            body += &(app.text.get("network.content.unknown") + "\n");
        }
        for piece in pieces {
            body += &show(app, piece);
        }
    }
    body
}

fn show(app: &App, piece: &Piece) -> String {
    let kind = app.text.get(match piece.kind {
        PieceKind::Prompt => "context.author.user",
        PieceKind::Added => "network.content.added",
        PieceKind::Result => "context.part.results",
        PieceKind::Reply => "context.author.agent",
        PieceKind::Thinking => "network.content.thinking",
        PieceKind::Call => "network.content.call",
        PieceKind::Input => "network.content.input",
        PieceKind::Output => "network.content.output",
    });
    let title = piece.title.as_deref().map(line).unwrap_or_default();
    format!(
        "{}\n{}\n",
        joined(&[&format!("[{kind}]"), &title]),
        block(&piece.text)
    )
}
