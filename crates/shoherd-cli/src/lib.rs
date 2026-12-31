//! `shoherd` コマンド。アプリの実行ファイルも、引数を付けて動かすと同じものになる。

mod app;
mod args;
mod context;
mod disk;
mod history;
mod mcp;
mod network;
mod sessions;
mod text;
mod watch;

use std::error::Error;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use shoherd_adapters::{HarnessHomes, detect_log_sources};
use shoherd_core::{LogSource, MarkColor, SourceState};
use shoherd_service::{OpenWith, Store, config_dir};

use crate::app::{App, Outcome, finish};
use crate::text::Text;

/// Keep your herd of AI coding agents in view
///
/// IDs can be shortened as long as they stay unique. ShoHerd never deletes conversations or stops
/// processes from the command line.
#[derive(Parser)]
#[command(name = "shoherd", bin_name = "shoherd", version)]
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
    /// List your sessions
    Sessions(sessions::List),
    /// Show one session
    Session(One),
    /// Open a session in the tool it runs in
    Open {
        #[command(flatten)]
        one: One,
        /// Open its folder in the file manager, a terminal or an editor instead
        #[arg(long, value_parser = args::one_of::<OpenWith>())]
        with: Option<OpenWith>,
    },
    /// Stop watching sessions
    Exclude(Many),
    /// Watch sessions again
    Include(Many),
    /// Mark a session with a color
    Label {
        #[command(flatten)]
        one: One,
        #[arg(value_parser = args::one_of::<Chosen>())]
        color: Chosen,
    },
    /// Show what is being sent to the agent in a session
    Context(context::Wanted),
    /// Show the traffic of a session
    Network(network::Wanted),
    /// List the files and folders a session created
    Files(disk::Files),
    /// List stored conversations, or read one
    History(history::Wanted),
    /// List what agents remember, or read it
    Memory(disk::Memory),
    /// Show how much space AI agents use
    Storage(disk::Storage),
    /// Let an agent use ShoHerd, as an MCP server on standard input and output
    Mcp,
}

/// 色か、色なし。`Option` のままだと、clap が省略できる引数とみなす。
type Chosen = std::option::Option<MarkColor>;

#[derive(Args)]
struct One {
    /// Session (its ID can be shortened)
    id: String,
    /// Print JSON
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Many {
    /// Sessions (their IDs can be shortened)
    #[arg(required = true)]
    ids: Vec<String>,
    /// Print JSON
    #[arg(long)]
    json: bool,
}

/// 引数のとおりに動かし、終わるまで待つ。
pub fn start() -> Result<ExitCode, Box<dyn Error>> {
    let command = Cli::parse().command;
    match &command {
        Command::Status { json } => {
            return Ok(finish(status(*json)?, *json)?);
        }
        Command::Watch { json, once } => {
            watch::run(*json, *once)?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Mcp => {
            mcp::serve()?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Context(wanted) => {
            if let Some(selector) = &wanted.session_id {
                return context::report(selector);
            }
        }
        _ => {}
    }
    let (outcome, as_json) = run(&App::new()?, &command);
    Ok(finish(outcome, as_json)?)
}

/// 結果と、JSON で出すか。
fn run(app: &App, command: &Command) -> (Outcome, bool) {
    match command {
        // `start` が、`App` を作らずに動かす。
        Command::Status { .. } | Command::Watch { .. } | Command::Mcp => {
            (Ok(String::new().into()), false)
        }
        Command::Sessions(wanted) => (sessions::list(app, wanted), wanted.json),
        Command::Session(one) => (sessions::show(app, &one.id, one.json), one.json),
        Command::Open { one, with } => (sessions::open(app, &one.id, *with, one.json), one.json),
        Command::Exclude(many) => (
            sessions::exclude(app, &many.ids, true, many.json),
            many.json,
        ),
        Command::Include(many) => (
            sessions::exclude(app, &many.ids, false, many.json),
            many.json,
        ),
        Command::Label { one, color } => {
            (sessions::label(app, &one.id, *color, one.json), one.json)
        }
        Command::Context(wanted) => (context::run(app, wanted), wanted.json),
        Command::Network(wanted) => (network::run(app, wanted), wanted.json),
        Command::Files(wanted) => (disk::files(app, wanted), wanted.shown.json),
        Command::History(wanted) => (history::run(app, wanted), wanted.json),
        Command::Memory(wanted) => (disk::memory(app, wanted), wanted.picked.shown.json),
        Command::Storage(wanted) => (disk::storage(app, wanted), wanted.picked.shown.json),
    }
}

fn status(as_json: bool) -> Result<Outcome, Box<dyn Error>> {
    let sources = detect_log_sources(&HarnessHomes::from_env()?);
    if as_json {
        return Ok(app::json(&sources));
    }
    let text = Text::new(Store::open_read_only(&config_dir()?).settings());
    let lines = sources.iter().map(|source| describe(source, text) + "\n");
    Ok(Ok(lines.collect::<String>().into()))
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

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::*;

    /// 削除とプロセスの終了は、コマンドにしない。増やすときは、docs/V0.2.0.md の決定を確かめる。
    #[test]
    fn only_the_agreed_commands_exist() {
        let command = Cli::command();
        let names: Vec<_> = command
            .get_subcommands()
            .map(|one| one.get_name())
            .collect();
        let agreed = [
            "status", "watch", "sessions", "session", "open", "exclude", "include", "label",
            "context", "network", "files", "history", "memory", "storage", "mcp",
        ];
        assert_eq!(names, agreed);
        Cli::command().debug_assert();
    }
}
