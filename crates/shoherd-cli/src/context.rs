//! `shoherd context`

use std::error::Error;
use std::io;
use std::process::ExitCode;

use clap::Args;
use serde_json::json;
use shoherd_adapters::HarnessHomes;
use shoherd_core::{Context, ContextPart, ContextReport, Harness, PartKind};
use shoherd_service::{ReportError, Store, config_dir, context_report};

use crate::app::{App, Failure, Outcome, Reply, finish, json};
use crate::args;
use crate::history;
use crate::text::{block, line};

#[derive(Args)]
pub struct Wanted {
    /// Session or stored conversation (its ID can be shortened)
    #[arg(required_unless_present = "session_id")]
    id: Option<String>,
    /// Whole session ID, or <tool>:<ID> (claude-code, codex, agy, grok, opencode). Needs --json
    #[arg(long, requires = "json", conflicts_with_all = ["id", "part", "full"])]
    pub session_id: Option<String>,
    /// Show the contents of one part
    #[arg(long, value_parser = args::one_of::<PartKind>(), conflicts_with = "full")]
    part: Option<PartKind>,
    /// Show everything as Markdown
    #[arg(long)]
    full: bool,
    /// Print JSON
    #[arg(long)]
    pub json: bool,
}

/// 調べたセッションか、保存された会話。
pub struct Source {
    pub id: String,
    pub harness: Harness,
    pub title: Option<String>,
    pub context: Context,
}

pub fn run(app: &App, wanted: &Wanted) -> Outcome {
    let source = find(app, wanted.id.as_deref().unwrap_or_default())?;
    let context = &source.context;
    if wanted.full {
        if wanted.json {
            return json(&json!({
                "id": source.id,
                "title": source.title,
                "context": context,
            }));
        }
        let document = app.api.context_document(source.title.as_deref(), context);
        return Ok(block(&document.text).into());
    }
    if let Some(kind) = wanted.part {
        let part = part_of(&context.parts, kind)
            .ok_or_else(|| Failure::new("not-found", app.text.get("context.missing")))?;
        if wanted.json {
            return json(&json!({ "id": source.id, "part": part }));
        }
        return Ok(block(&app.api.part_document(part)).into());
    }
    if wanted.json {
        let own = source.id.split_once(':').map_or("", |(_, own)| own);
        return json(&ContextReport::new(source.harness, own, context));
    }
    let title = source.title.as_deref().map(line);
    let title = title.unwrap_or_else(|| app.text.get("session.untitled"));
    let outline = app.api.context_outline(context);
    Ok(Reply {
        body: format!("{title}\n{}\n\n{outline}", line(&source.id)),
        note: None,
    })
}

/// 一覧のセッションから探し、なければ保存された会話から探す。
pub fn find(app: &App, given: &str) -> Result<Source, Failure> {
    app.api.refresh();
    let listed = app.session(given);
    match listed {
        Ok(session) => {
            let context = app.api.context(&session.id);
            Ok(Source {
                context: context.map_err(|error| app.failure(&error))?,
                id: session.id,
                harness: session.harness,
                title: session.title,
            })
        }
        Err(failure) if failure.code != "not-found" => Err(failure),
        Err(_) => {
            let archive = app.api.archive();
            let id = history::find(app, &archive, given)?;
            let one = app.api.conversation(&archive, id);
            let one = one.map_err(|error| app.failure(&error))?;
            let context = archive.context(id);
            Ok(Source {
                context: context.map_err(|error| app.failure(&error))?,
                id: one.id,
                harness: one.harness,
                title: one.title,
            })
        }
    }
}

fn part_of(parts: &[ContextPart], kind: PartKind) -> Option<&ContextPart> {
    let inner = parts.iter().flat_map(|part| &part.parts);
    parts.iter().chain(inner).find(|part| part.kind == kind)
}

/// 0.1.11 で公開した `--session-id … --json`。書き方と JSON の項目を変えない。
pub fn report(selector: &str) -> Result<ExitCode, Box<dyn Error>> {
    let store = Store::open_read_only(&config_dir()?);
    let settings = store.settings();
    let homes = settings.homes(&HarnessHomes::from_env()?);
    let outcome = match context_report(&homes, settings, selector) {
        Ok(report) => json(&report),
        Err(error) => Err(failure(&error)),
    };
    let code: io::Result<_> = finish(outcome, true);
    Ok(code?)
}

fn failure(error: &ReportError) -> Failure {
    let mut failure = Failure::new(error.code(), error.to_string());
    if let ReportError::Ambiguous(candidates) = error {
        failure.candidates.clone_from(candidates);
    }
    failure
}
