//! Claude のデスクトップアプリが持つ、セッションの対応表。

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    session_id: String,
    cli_session_id: Option<String>,
}

/// Claude Code のセッション ID から、アプリの中での ID（`local_…`）を引く。
///
/// `claude://resume` は、アプリで開いているセッションを複製してしまう。アプリの ID なら複製しない。
pub fn desktop_session(home: &Path, cli_session_id: &str) -> Option<String> {
    let base = if cfg!(target_os = "macos") {
        "Library/Application Support/Claude"
    } else {
        ".config/Claude"
    };
    // `<アカウント>/<組織>/local_<ID>.json` に置かれている。
    let accounts = children(&home.join(base).join("claude-code-sessions"));
    let organizations = accounts.iter().flat_map(|account| children(account));
    organizations
        .flat_map(|organization| children(&organization))
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .filter_map(|path| serde_json::from_slice::<Entry>(&fs::read(path).ok()?).ok())
        .find(|entry| entry.cli_session_id.as_deref() == Some(cli_session_id))
        .map(|entry| entry.session_id)
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_inside_the_app_is_found_by_the_harness_session() {
        let home = tempfile::tempdir().unwrap();
        let base = if cfg!(target_os = "macos") {
            "Library/Application Support/Claude"
        } else {
            ".config/Claude"
        };
        let dir = home.path().join(base).join("claude-code-sessions/a/b");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("local_1.json"),
            r#"{"sessionId":"local_1","cliSessionId":"s1"}"#,
        )
        .unwrap();
        fs::write(dir.join("local_2.json"), r#"{"sessionId":"local_2"}"#).unwrap();
        fs::write(dir.join("local_3.json"), "broken").unwrap();
        assert_eq!(desktop_session(home.path(), "s1"), Some("local_1".into()));
        assert_eq!(desktop_session(home.path(), "s2"), None);
    }
}
