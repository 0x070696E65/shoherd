mod context;
mod text;
mod watch;

use std::error::Error;
use std::io::{self, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use shoherd_adapters::{HarnessHomes, detect_log_sources};
use shoherd_core::{LogSource, SourceState};
use shoherd_service::{Store, config_dir};

use crate::text::Text;

/// Keep your herd of AI coding agents in view
#[derive(Parser)]
#[command(name = "shoherd", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show where each tool's data was found
    Status {
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Keep showing your sessions
    Watch {
        /// Print one line of JSON per update
        #[arg(long)]
        json: bool,
        /// Print once and exit
        #[arg(long)]
        once: bool,
    },
    /// Summarize what is being sent in one session, without its contents
    Context {
        /// Session ID, or <tool>:<ID> (claude-code, codex, agy, grok, opencode)
        #[arg(long)]
        session_id: String,
        /// Print JSON (currently the only format)
        #[arg(long, required = true)]
        json: bool,
    },
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    match Cli::parse().command {
        Command::Status { json } => status(json)?,
        Command::Watch { json, once } => watch::run(json, once)?,
        Command::Context { session_id, .. } => return context::run(&session_id),
    }
    Ok(ExitCode::SUCCESS)
}

fn status(json: bool) -> Result<(), Box<dyn Error>> {
    let sources = detect_log_sources(&HarnessHomes::from_env()?);

    let mut out = io::stdout().lock();
    if json {
        writeln!(out, "{}", serde_json::to_string_pretty(&sources)?)?;
    } else {
        let text = Text::new(Store::open_read_only(&config_dir()?).settings());
        for source in &sources {
            writeln!(out, "{}", describe(source, text))?;
        }
    }
    Ok(())
}

fn describe(source: &LogSource, text: Text) -> String {
    let state = match &source.state {
        SourceState::Found {
            log_files,
            unreadable: 0,
        } => text.fill("cli.logs", &[("count", &log_files.to_string())]),
        SourceState::Found {
            log_files,
            unreadable,
        } => text.fill(
            "cli.logsUnreadable",
            &[
                ("count", &log_files.to_string()),
                ("unreadable", &unreadable.to_string()),
            ],
        ),
        SourceState::Missing => text.get("cli.missing"),
        SourceState::Unreadable { reason } => text.fill("detail.failed", &[("reason", reason)]),
    };
    format!("{:<12} {state}  {}", source.label, source.path.display())
}
