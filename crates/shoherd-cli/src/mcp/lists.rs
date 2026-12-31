//! 一覧を返す道具。会話の中身は入れず、省いたときは、省いたことを書く。

use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use shoherd_core::{DiskEntry, DiskSource, DiskView, Millis, Session, Status};
use shoherd_service::HistoryFilter;

use super::files::{Files, WITHHELD};
use super::{Answer, asked};
use crate::app::{App, Failure};
use crate::args::{self, Named};
use crate::sessions::List;
use crate::text::line;
use crate::watch::summary;

const USUAL: usize = 30;
const MOST: usize = 100;

/// 一覧のうち、1回に返す分。
#[derive(Clone, Copy)]
pub struct Page {
    offset: usize,
    limit: usize,
}

impl Page {
    pub fn new(limit: Option<usize>, offset: Option<usize>) -> Self {
        Self {
            offset: offset.unwrap_or(0),
            limit: limit.unwrap_or(USUAL).clamp(1, MOST),
        }
    }

    pub fn of<T>(self, all: impl IntoIterator<Item = T>) -> Vec<T> {
        all.into_iter().skip(self.offset).take(self.limit).collect()
    }

    /// 件数と、続きがあるときの取り方を添える。
    pub fn close(self, mut answer: Value, shown: usize, count: usize) -> Value {
        answer["count"] = json!(count);
        let end = self.offset + shown;
        if end < count {
            answer["nextOffset"] = json!(end);
            let first = self.offset + 1;
            answer["more"] = json!(format!(
                "Showing {first}-{end} of {count}. Pass offset {end} to continue."
            ));
        }
        answer
    }
}

/// 値のない項目を除いた、1行の JSON。
pub fn answer(mut value: Value) -> Answer {
    trim(&mut value);
    Ok(vec![value.to_string()])
}

fn trim(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, field| !field.is_null());
            fields.values_mut().for_each(trim);
        }
        Value::Array(items) => items.iter_mut().for_each(trim),
        _ => {}
    }
}

/// `2026-12-31T10:05:00+09:00`
pub fn time(at: Millis) -> Option<String> {
    let at = Timestamp::from_millisecond(at).ok()?;
    let at = at.to_zoned_datetime(TimeZone::system());
    Some(at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
}

pub fn seconds(duration: Millis) -> f64 {
    (duration as f64 / 100.0).round() / 10.0
}

/// 選択肢の名前。引数に渡すものと同じになる。
pub fn name_of<T: Named + PartialEq>(value: &T) -> Option<&'static str> {
    let mut choices = T::choices().into_iter();
    choices.find(|(_, one)| one == value).map(|(name, _)| name)
}

pub fn sessions(app: &App, asked: asked::Sessions) -> Answer {
    app.measure();
    let snapshot = app.api.snapshot();
    let page = Page::new(asked.limit, asked.offset);
    let all = asked.all.unwrap_or(false);
    let status: Vec<_> = asked.status.into_iter().flatten().collect();
    let by_status = !status.is_empty();
    let wanted = List {
        status: status.into_iter().map(|one| one.0).collect(),
        tool: asked.tool.map(|one| one.0),
        project: asked.project,
        since: None,
        limit: None,
        all,
        json: true,
    };
    let found = snapshot.sessions.iter();
    let found = found.filter(|one| wanted.accepts(one, app.now));
    let (listed, finished): (Vec<_>, Vec<_>) =
        found.partition(|one| all || by_status || !is_finished(one.status));
    let shares = app.api.settings().share_contents;
    let count = listed.len();
    let rows: Vec<_> = page
        .of(listed)
        .into_iter()
        .map(|one| session(app, one, shares))
        .collect();
    let shown = rows.len();
    let hidden = (!finished.is_empty()).then(|| {
        let count = finished.len();
        format!("{count} finished sessions aren’t listed. Pass all to include them.")
    });
    answer(page.close(
        json!({ "sessions": rows, "takenAt": time(snapshot.taken_at), "finished": hidden }),
        shown,
        count,
    ))
}

/// 利用者が何もしなくてよいもの。
fn is_finished(status: Status) -> bool {
    matches!(status, Status::Completed | Status::Stopped)
}

fn session(app: &App, one: &Session, shares: bool) -> Value {
    let now = app.now;
    // 今していることには、会話の文とコマンドが入る。
    let doing = shares.then(|| line(&summary(&one.summary, now, app.text)));
    let process = &one.process;
    let gpu = process.gpu.round();
    json!({
        "id": one.id,
        "title": one.title,
        "tool": one.harness.key(),
        "app": one.origin.label(),
        "status": name_of(&one.status),
        "doing": doing.filter(|text| !text.is_empty()),
        "project": Some(&one.project).filter(|project| !project.is_empty()),
        "folder": one.cwd,
        "lastActive": time(one.last_io),
        "runningSeconds": one.turn_started_at.map(|at| seconds(now - at)),
        "lastTurnSeconds": one.last_duration.map(seconds),
        "cpuPercent": process.cpu.map(|cpu| cpu.round()),
        "gpuPercent": (gpu >= 1.0).then_some(gpu),
        "memoryBytes": process.memory,
        "pid": process.pid,
        "contextTokens": one.context_tokens,
        "conflictsWith": Some(&one.conflicts).filter(|peers| !peers.is_empty()),
        "color": one.color.and_then(|color| name_of(&Some(color))),
        "watched": one.excluded.then_some(false),
    })
}

pub fn session_files(app: &App, files: &Files, asked: &asked::SessionFiles) -> Answer {
    app.api.refresh();
    let session = app.session(&asked.id)?;
    let made = app.api.session_files(&session.id);
    let made = made.map_err(|error| app.failure(&error))?;
    let page = Page::new(asked.limit, asked.offset);
    let rows: Vec<_> = page
        .of(&made.list.parts)
        .into_iter()
        .map(|part| {
            if part.editable {
                files.allow(Path::new(&part.name));
            }
            json!({
                "path": part.name,
                "bytes": part.bytes,
                "modified": part.modified_at.and_then(time),
            })
        })
        .collect();
    let shown = rows.len();
    let body = json!({ "files": rows, "bytes": made.bytes });
    answer(page.close(body, shown, made.list.count))
}

pub fn conversations(app: &App, asked: asked::Conversations) -> Answer {
    let since = asked.since.as_deref().map(args::span).transpose();
    let since = since.map_err(|error| Failure::new("invalid", error))?;
    let page = Page::new(asked.limit, asked.offset);
    let filter = HistoryFilter {
        harness: asked.tool.map(|one| one.0),
        project: asked.project,
        since: since.map(|since| app.now - since),
        limit: page.offset.saturating_add(page.limit),
    };
    let history = app.api.history(&app.api.archive(), &filter);
    let rows: Vec<_> = page
        .of(&history.conversations)
        .into_iter()
        .map(|one| {
            json!({
                "id": one.id,
                "title": one.title,
                "tool": one.harness.key(),
                "folder": one.cwd,
                "bytes": one.bytes,
                "modified": time(one.modified_at),
            })
        })
        .collect();
    let shown = rows.len();
    answer(page.close(json!({ "conversations": rows }), shown, history.count))
}

/// ファイルごとに1行にする。中身を渡さない設定なら、場所も返さない。
pub fn memories(app: &App, files: &Files, asked: &asked::Memories) -> Answer {
    let shares = app.api.settings().share_contents;
    let report = app.api.disk(DiskView::Memory);
    let tool = asked.tool.as_ref().map(|one| DiskSource::from(one.0));
    let is_wanted = |entry: &&DiskEntry| {
        let is_in = |project: &String| {
            let path = entry.path.as_deref().unwrap_or(&entry.location);
            path.to_string_lossy().contains(project.as_str())
        };
        tool.is_none_or(|tool| tool == entry.source) && asked.project.as_ref().is_none_or(is_in)
    };
    let entries = report.entries.iter().filter(is_wanted);
    let all: Vec<_> = entries
        .flat_map(|entry| entry.parts.iter().map(move |part| (entry, part)))
        .collect();
    let page = Page::new(asked.limit, asked.offset);
    let count = all.len();
    let rows: Vec<_> = page
        .of(all)
        .into_iter()
        .map(|(entry, part)| {
            let path = entry.location.join(&part.name);
            if shares && part.editable {
                files.allow(&path);
            }
            json!({
                "path": shares.then_some(&path),
                "name": (!shares).then_some(&part.name),
                "project": entry.path,
                "tool": entry.source.key(),
                "bytes": part.bytes,
                "modified": modified(&path),
            })
        })
        .collect();
    let shown = rows.len();
    let withheld = (!shares).then_some(WITHHELD);
    let body = json!({ "files": rows, "withheld": withheld });
    answer(page.close(body, shown, count))
}

fn modified(path: &Path) -> Option<String> {
    let at = fs::metadata(path).ok()?.modified().ok()?;
    let at = at.duration_since(UNIX_EPOCH).ok()?.as_millis();
    time(at.try_into().ok()?)
}
