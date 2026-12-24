mod watch;

use std::error::Error;
use std::io::{self, Write};

use capataz_adapters::{HarnessHomes, detect_log_sources};
use capataz_core::{LogSource, SourceState};
use clap::{Parser, Subcommand};

/// AI エージェントの現場監督
#[derive(Parser)]
#[command(name = "capataz", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 会話ログの保存先を検出して表示する
    Status {
        /// JSON で出力する
        #[arg(long)]
        json: bool,
    },
    /// 動いているセッションを監視して表示する
    Watch {
        /// 1回ごとに1行の JSON で出力する
        #[arg(long)]
        json: bool,
        /// 1回だけ表示して終わる
        #[arg(long)]
        once: bool,
    },
}

fn main() -> Result<(), Box<dyn Error>> {
    match Cli::parse().command {
        Command::Status { json } => status(json),
        Command::Watch { json, once } => watch::run(json, once),
    }
}

fn status(json: bool) -> Result<(), Box<dyn Error>> {
    let sources = detect_log_sources(&HarnessHomes::from_env()?);

    let mut out = io::stdout().lock();
    if json {
        writeln!(out, "{}", serde_json::to_string_pretty(&sources)?)?;
    } else {
        for source in &sources {
            writeln!(out, "{}", describe(source))?;
        }
    }
    Ok(())
}

fn describe(source: &LogSource) -> String {
    let state = match &source.state {
        SourceState::Found {
            log_files,
            unreadable: 0,
        } => format!("ログ {log_files} 件"),
        SourceState::Found {
            log_files,
            unreadable,
        } => format!("ログ {log_files} 件（読めない項目 {unreadable} 件）"),
        SourceState::Missing => "見つかりません".to_owned(),
        SourceState::Unreadable { reason } => format!("読めません: {reason}"),
    };
    format!("{:<12} {state}  {}", source.label, source.path.display())
}
