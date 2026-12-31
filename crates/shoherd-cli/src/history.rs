//! `shoherd history`。保存されている会話の一覧と、その中身。

use std::ops::Range;

use clap::Args;
use serde_json::json;
use shoherd_core::{Harness, Millis, Remark};
use shoherd_service::{Archive, HistoryFilter, HistoryRow};

use crate::app::{App, Failure, Outcome, Reply, json, select, short_ids};
use crate::args;
use crate::text::{block, date, joined, line, size};

/// 一覧に出す会話の数。
const LISTED: usize = 30;
/// 1度に出す発言の数。
const READ: usize = 20;

#[derive(Args)]
pub struct Wanted {
    /// Conversation to read (its ID can be shortened). Lists conversations when omitted
    id: Option<String>,
    /// Only conversations of this tool
    #[arg(long, value_parser = args::one_of::<Harness>(), conflicts_with = "id")]
    tool: Option<Harness>,
    /// Only conversations whose folder contains this text
    #[arg(long, conflicts_with = "id")]
    project: Option<String>,
    /// Only conversations written within this time (30m, 24h, 7d)
    #[arg(long, value_parser = args::span, conflicts_with = "id")]
    since: Option<Millis>,
    /// Show at most this many: 30 conversations or the last 20 messages by default
    #[arg(long, conflicts_with = "all")]
    limit: Option<usize>,
    /// Read the messages before this number
    #[arg(long, requires = "id")]
    before: Option<usize>,
    /// Show everything
    #[arg(long)]
    all: bool,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

impl Wanted {
    fn limit(&self, usual: usize) -> usize {
        let limit = self.limit.unwrap_or(usual);
        if self.all { usize::MAX } else { limit }
    }
}

pub fn run(app: &App, wanted: &Wanted) -> Outcome {
    let archive = app.api.archive();
    match &wanted.id {
        Some(id) => read(app, &archive, find(app, &archive, id)?, wanted),
        None => list(app, &archive, wanted),
    }
}

/// 縮めた ID から、会話を1つ選ぶ。
pub fn find<'a>(app: &App, archive: &'a Archive, given: &str) -> Result<&'a str, Failure> {
    select(archive.ids(), given).map_err(|found| {
        let missing = app.text.fill("cli.noConversation", &[("id", given)]);
        app.unmatched(missing, given, &found)
    })
}

fn list(app: &App, archive: &Archive, wanted: &Wanted) -> Outcome {
    let filter = HistoryFilter {
        harness: wanted.tool,
        project: wanted.project.clone(),
        since: wanted.since.map(|since| app.now - since),
        limit: wanted.limit(LISTED),
    };
    let history = app.api.history(archive, &filter);
    if wanted.json {
        return json(&history);
    }
    let short = short_ids(archive.ids());
    let count = history.count.to_string();
    let mut body = app.text.fill("disk.conversations", &[("count", &count)]) + "\n";
    for one in &history.conversations {
        body += &format!("\n{}\n", title(app, one));
        body += &format!("  {}\n", about(app, one));
        body += &format!("  {}\n", line(short[one.id.as_str()]));
    }
    let note = app.rest(history.count - history.conversations.len());
    Ok(Reply { body, note })
}

fn title(app: &App, one: &HistoryRow) -> String {
    let title = one.title.as_deref().map(line);
    title.unwrap_or_else(|| app.text.get("session.untitled"))
}

fn about(app: &App, one: &HistoryRow) -> String {
    let place = match &one.cwd {
        Some(cwd) => app.path(cwd),
        None if one.has_no_project => app.text.get("row.noProject"),
        None => app.text.get("row.noWorkspace"),
    };
    joined(&[
        one.harness.label(),
        &date(one.modified_at, app.now),
        &size(one.bytes),
        &place,
    ])
}

fn read(app: &App, archive: &Archive, id: &str, wanted: &Wanted) -> Outcome {
    let one = (app.api.conversation(archive, id)).map_err(|error| app.failure(&error))?;
    let remarks = archive.remarks(id).map_err(|error| app.failure(&error))?;
    let count = remarks.len();
    let end = (wanted.before).map_or(count, |before| before.saturating_sub(1).min(count));
    let start = end.saturating_sub(wanted.limit(READ));
    let shown = &remarks[start..end];
    if wanted.json {
        let messages = shown.iter().zip(start + 1..).map(|(remark, number)| {
            json!({
                "number": number,
                "author": remark.author,
                "at": remark.at,
                "text": remark.text,
            })
        });
        let messages: Vec<_> = messages.collect();
        return json(&json!({"conversation": one, "messages": messages, "count": count}));
    }
    let body = transcript(app, &one, &remarks, start..end);
    // 前の発言を読む書き方を、そのまま使える形で示す。
    let note = (start > 0).then(|| {
        let command = format!("shoherd history {id} --before {}", start + 1);
        let values = [("count", &*start.to_string()), ("command", &command)];
        app.text.fill("cli.earlier", &values)
    });
    Ok(Reply { body, note })
}

/// 題名と、`shown` の範囲の発言。発言には、始めから数えた番号を付ける。
pub fn transcript(app: &App, one: &HistoryRow, remarks: &[Remark], shown: Range<usize>) -> String {
    let mut body = format!("{}\n{}\n", title(app, one), about(app, one));
    let numbers = shown.start + 1..;
    for (remark, number) in remarks[shown].iter().zip(numbers) {
        body += &format!("\n{}\n", heading(app, remark, number, remarks.len()));
        body += &format!("{}\n", block(&remark.text));
    }
    body
}

fn heading(app: &App, remark: &Remark, number: usize, count: usize) -> String {
    let author = app
        .text
        .get(&format!("context.author.{}", remark.author.key()));
    let at = remark.at.map(|at| date(at, app.now)).unwrap_or_default();
    format!(
        "── {}",
        joined(&[&format!("{number}/{count}"), &author, &at])
    )
}
