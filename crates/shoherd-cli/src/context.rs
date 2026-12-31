//! `shoherd context`

use std::error::Error;
use std::io::{self, Write};
use std::process::ExitCode;

use serde_json::json;
use shoherd_adapters::HarnessHomes;
use shoherd_service::{ReportError, Store, config_dir, context_report};

pub fn run(selector: &str) -> Result<ExitCode, Box<dyn Error>> {
    let store = Store::open_read_only(&config_dir()?);
    let settings = store.settings();
    let homes = settings.homes(&HarnessHomes::from_env()?);

    let (output, code) = match context_report(&homes, settings, selector) {
        Ok(report) => (serde_json::to_string_pretty(&report)?, ExitCode::SUCCESS),
        Err(error) => {
            eprintln!("{}", failure(&error));
            return Ok(ExitCode::FAILURE);
        }
    };
    match writeln!(io::stdout().lock(), "{output}") {
        // `| head` などで読み手が閉じたら、静かに終わる。
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(code),
        result => Ok(result.map(|()| code)?),
    }
}

fn failure(error: &ReportError) -> serde_json::Value {
    let mut body = json!({"code": error.code(), "message": error.to_string()});
    if let ReportError::Ambiguous(candidates) = error {
        body["candidates"] = json!(candidates);
    }
    json!({ "error": body })
}
