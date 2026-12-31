//! `shoherd files`、`memory`、`storage`。ファイルとフォルダの一覧と、メモリの中身。

use std::path::{Path, PathBuf};

use clap::Args;
use serde_json::json;
use shoherd_core::{DiskEntry, DiskFolder, DiskPart, DiskSource, DiskView};

use crate::app::{App, Failure, Outcome, Reply, json};
use crate::args;
use crate::text::{block, date, joined, line, size};

/// 1度に出す行の数。
const LISTED: usize = 30;

#[derive(Args)]
pub struct Files {
    /// Session (its ID can be shortened)
    id: String,
    /// Folder to look into
    path: Option<String>,
    #[command(flatten)]
    pub shown: Shown,
}

#[derive(Args)]
pub struct Memory {
    /// Project folder, or the folder the memory is stored in
    place: Option<String>,
    /// File to read
    #[arg(requires = "place")]
    file: Option<String>,
    #[command(flatten)]
    pub picked: Picked,
}

#[derive(Args)]
pub struct Storage {
    /// Folder from the list
    place: Option<String>,
    /// Folder to look into, inside that folder
    #[arg(requires = "place")]
    path: Option<String>,
    #[command(flatten)]
    pub picked: Picked,
}

#[derive(Args)]
pub struct Picked {
    /// Only data of this tool
    #[arg(long, value_parser = args::one_of::<DiskSource>())]
    tool: Option<DiskSource>,
    #[command(flatten)]
    pub shown: Shown,
}

#[derive(Args)]
pub struct Shown {
    /// Show at most this many
    #[arg(long, default_value_t = LISTED)]
    limit: usize,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

/// セッションが作ったファイルとフォルダ。
pub fn files(app: &App, wanted: &Files) -> Outcome {
    app.api.refresh();
    let session = app.session(&wanted.id)?;
    let failed = |error| app.failure(&error);
    if let Some(given) = &wanted.path {
        let base = session.cwd.clone().unwrap_or_default();
        let path = app.within(&base, given);
        let folder = app.api.session_folder(&session.id, &path).map_err(failed)?;
        return listing(app, &app.path(&path), &folder, None, &wanted.shown);
    }
    let made = app.api.session_files(&session.id).map_err(failed)?;
    if made.list.count == 0 && !wanted.shown.json {
        return Ok((app.text.get("detail.noFiles") + "\n").into());
    }
    let title = session.title.as_deref().map(line);
    let title = title.unwrap_or_else(|| app.text.get("session.untitled"));
    listing(app, &title, &made.list, Some(made.bytes), &wanted.shown)
}

/// フォルダの中の1段分。
fn listing(
    app: &App,
    title: &str,
    folder: &DiskFolder,
    bytes: Option<u64>,
    shown: &Shown,
) -> Outcome {
    let parts: Vec<_> = folder.parts.iter().take(shown.limit).collect();
    let bytes = bytes.unwrap_or_else(|| folder.parts.iter().map(|part| part.bytes).sum());
    if shown.json {
        return json(&json!({"parts": parts, "count": folder.count, "bytes": bytes}));
    }
    let count = folder.count.to_string();
    let count = app.text.fill("disk.items", &[("count", &count)]);
    let mut body = format!("{title}\n{}\n\n", joined(&[&size(bytes), &count]));
    for part in &parts {
        body += &row(app, part);
    }
    Ok(Reply {
        body,
        note: app.rest(folder.count - parts.len()),
    })
}

fn row(app: &App, part: &DiskPart) -> String {
    let at = part.modified_at.map(|at| date(at, app.now));
    let name = Path::new(&part.name);
    let name = if name.is_absolute() {
        // `app.path` は、フォルダの印の `/` を落とす。
        let end = if part.name.ends_with('/') { "/" } else { "" };
        app.path(name) + end
    } else {
        line(&part.name)
    };
    let title = part.title.as_deref().map(line).unwrap_or_default();
    let columns = [&at.unwrap_or_default(), &name, &title];
    format!(
        "{:>9}  {}\n",
        size(part.bytes),
        joined(&columns.map(String::as_str))
    )
}

pub fn memory(app: &App, wanted: &Memory) -> Outcome {
    let report = app.api.disk(DiskView::Memory);
    let entries = wanted.picked.of(&report.entries);
    let Some(place) = &wanted.place else {
        return places(app, &entries, &wanted.picked.shown);
    };
    let entry = pick(app, &entries, place)?;
    let Some(file) = &wanted.file else {
        return parts_of(app, entry, &wanted.picked.shown);
    };
    let text = app.api.memory_text(&entry.id, file);
    let text = text.map_err(|error| app.failure(&error))?;
    if wanted.picked.shown.json {
        let path = entry.location.join(file);
        return json(&json!({ "path": path, "text": text }));
    }
    let text = block(&text);
    let end = if text.ends_with('\n') { "" } else { "\n" };
    Ok((text + end).into())
}

pub fn storage(app: &App, wanted: &Storage) -> Outcome {
    let shown = &wanted.picked.shown;
    if !shown.json {
        // 記録の多い PC では、10秒以上かかる。
        eprintln!("{}", app.text.get("disk.measuring"));
    }
    let report = app.api.disk(DiskView::Storage);
    let entries = wanted.picked.of(&report.entries);
    let Some(place) = &wanted.place else {
        return places(app, &entries, shown);
    };
    let entry = pick(app, &entries, place)?;
    if entry.folder.is_none() && wanted.path.is_none() {
        return parts_of(app, entry, shown);
    }
    let path = wanted.path.as_deref().unwrap_or_default();
    let folder = app.api.disk_folder(&entry.id, path.trim_end_matches('/'));
    let folder = folder.map_err(|error| app.failure(&error))?;
    let title = app.path(&entry.location.join(path));
    listing(app, &title, &folder, None, shown)
}

impl Picked {
    fn of<'a>(&self, entries: &'a [DiskEntry]) -> Vec<&'a DiskEntry> {
        let is_picked = |entry: &&DiskEntry| self.tool.is_none_or(|tool| tool == entry.source);
        entries.iter().filter(is_picked).collect()
    }
}

/// 場所ごとの容量。大きい順
fn places(app: &App, entries: &[&DiskEntry], shown: &Shown) -> Outcome {
    let listed: Vec<_> = entries.iter().take(shown.limit).collect();
    let bytes = entries.iter().map(|entry| entry.bytes).sum();
    if shown.json {
        return json(&json!({"entries": listed, "count": entries.len(), "bytes": bytes}));
    }
    if entries.is_empty() {
        return Ok((app.text.get("disk.empty") + "\n").into());
    }
    let count = entries.len().to_string();
    let count = app.text.fill("disk.items", &[("count", &count)]);
    let mut body = joined(&[&size(bytes), &count]) + "\n\n";
    for entry in &listed {
        let at = entry.modified_at.map(|at| date(at, app.now));
        let kind = kind(app, entry);
        let columns = [
            &at.unwrap_or_default(),
            &name_of(app, entry),
            entry.source.label(),
            &kind,
            &entry.title.as_deref().map(line).unwrap_or_default(),
        ];
        body += &format!("{:>9}  {}\n", size(entry.bytes), joined(&columns));
    }
    Ok(Reply {
        body,
        note: app.rest(entries.len() - listed.len()),
    })
}

/// ツールが管理しているデータだけ、種類を書く。ほかは、見れば分かる。
fn kind(app: &App, entry: &DiskEntry) -> String {
    use shoherd_core::DiskKind::{
        Attachment, Cache, CreatedFolder, History, Log, Memory, Other, Program, Sqlite,
        VirtualMachine,
    };
    app.text.get(match entry.kind {
        CreatedFolder | Memory | History => return String::new(),
        Sqlite => "disk.kind.sqlite",
        VirtualMachine => "disk.kind.virtual-machine",
        Program => "disk.kind.program",
        Cache => "disk.kind.cache",
        Log => "disk.kind.log",
        Attachment => "disk.kind.attachment",
        Other => "disk.kind.other",
    })
}

fn name_of(app: &App, entry: &DiskEntry) -> String {
    match &entry.path {
        Some(path) => app.path(path),
        None => app.path(&entry.location),
    }
}

/// 1つの場所の、ファイルと容量。
fn parts_of(app: &App, entry: &DiskEntry, shown: &Shown) -> Outcome {
    if shown.json {
        return json(entry);
    }
    let folder = DiskFolder {
        parts: entry.parts.clone(),
        count: entry.count,
    };
    let title = app.path(&entry.location);
    listing(app, &title, &folder, Some(entry.bytes), shown)
}

/// 作業フォルダと、保存先。
fn places_of(entry: &DiskEntry) -> impl Iterator<Item = &Path> {
    let places = [entry.path.as_deref(), Some(entry.location.as_path())];
    places.into_iter().flatten()
}

/// 渡された場所の行。フォルダの名前だけでも、1つに決まればよい。
fn pick<'a>(app: &App, entries: &[&'a DiskEntry], given: &str) -> Result<&'a DiskEntry, Failure> {
    let path = app.absolute(given);
    // 記録された場所は、リンクをたどった後のことも、たどる前のこともある。
    let real = path.canonicalize().unwrap_or_else(|_| path.clone());
    let is_same = |entry: &&&DiskEntry| {
        entry.id == given || places_of(entry).any(|one| one == path || one == real)
    };
    let mut found: Vec<_> = entries.iter().filter(is_same).copied().collect();
    if found.is_empty() {
        let is_end = |entry: &&&DiskEntry| {
            places_of(entry).any(|one| one.ends_with(given.trim_end_matches('/')))
        };
        found = entries.iter().filter(is_end).copied().collect();
    }
    match found[..] {
        [one] => Ok(one),
        [] => {
            let missing = app.text.fill("cli.noMatch", &[("name", given)]);
            Err(Failure::new("not-found", missing))
        }
        _ => {
            let ids: Vec<_> = found.iter().map(|entry| entry.id.as_str()).collect();
            Err(app.unmatched(String::new(), given, &ids))
        }
    }
}

impl App {
    /// `base` からの場所か、絶対パス。
    fn within(&self, base: &Path, given: &str) -> PathBuf {
        if given.starts_with(['/', '~']) {
            self.absolute(given)
        } else {
            base.join(given.trim_end_matches('/'))
        }
    }
}
