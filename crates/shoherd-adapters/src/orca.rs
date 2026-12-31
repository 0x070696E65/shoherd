//! Orca の会話の名前と、Orca の端末で動かしたセッション。
//!
//! アプリでも、画面のない PC で動くサーバーでも、同じ DB に記録する。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::process::{ProcessInfo, open_files};
use crate::sqlite::{self, Stamp};

/// 保存先の中の、チャットの DB
const CHATS: &str = "agent-session-domain.db";
/// 保存先の中の、端末で動かしたセッションの DB
const TERMINALS: &str = "agent-hooks/agent-identities.db";

/// Orca のアプリか、サーバーか、そこからツールを動かすプロセスか。
///
/// Linux の画面の読み上げソフトも同じ名前なので、プログラムの場所で見分ける。
pub fn is_orca(process: &ProcessInfo) -> bool {
    let Some(program) = process.args.first().map(Path::new) else {
        return false;
    };
    let is_own = |part: &str| {
        let is_app = part.starts_with("Orca") && part.ends_with(".app");
        is_app
            || matches!(
                part,
                "orca-server" | "orca-terminal-host" | "orca-provider-exec"
            )
    };
    let mut parts = program.iter().filter_map(|part| part.to_str());
    parts.any(is_own)
}

/// 画面のない PC で動くサーバーか。
pub(crate) fn is_server(process: &ProcessInfo) -> bool {
    let is_script = |arg: &String| arg.ends_with("/orcad/orcad.js");
    process.args.iter().skip(1).any(is_script)
}

/// サーバーが開いている DB。
pub(crate) fn databases_of(pid: u32) -> Vec<String> {
    let files = open_files(pid).into_iter();
    let mut files: Vec<_> = files.filter(|path| path.ends_with(CHATS)).collect();
    files.sort();
    files.dedup();
    files
        .iter()
        .map(|path| path.display().to_string())
        .collect()
}

/// DB の場所から分かる、Orca の保存先。`ORCA_USER_DATA_PATH` で変えられる。
pub fn orca_home(database: &str) -> Option<&Path> {
    let database = Path::new(database);
    database.parent().filter(|_| database.ends_with(CHATS))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrcaData {
    /// ハーネスのセッション ID から、Orca での名前を引く。チャットにだけある
    pub names: HashMap<String, String>,
    /// Orca が動かした、ハーネスのセッション ID
    pub sessions: HashSet<String>,
}

/// 1つの DB から、最後に読めた内容。
#[derive(Debug)]
struct Source {
    path: PathBuf,
    stamp: Stamp,
    data: OrcaData,
}

/// DB が変わったときだけ読み直す。読めない間は、最後に読めた内容を使う。
#[derive(Debug, Default)]
pub struct OrcaReader {
    sources: Vec<Source>,
    data: OrcaData,
}

impl OrcaReader {
    pub fn refresh(&mut self, homes: &[PathBuf]) -> &OrcaData {
        let mut is_changed = false;
        for home in homes {
            is_changed |= self.reread(home.join(TERMINALS), read_terminals);
            is_changed |= self.reread(home.join(CHATS), read_chats);
        }
        if is_changed {
            self.data = OrcaData::default();
            for data in self.sources.iter().map(|source| source.data.clone()) {
                self.data.names.extend(data.names);
                self.data.sessions.extend(data.sessions);
            }
        }
        &self.data
    }

    /// 読み直したら `true`
    fn reread(
        &mut self,
        path: PathBuf,
        read: fn(&Connection) -> rusqlite::Result<OrcaData>,
    ) -> bool {
        if !path.exists() {
            return false;
        }
        let stamp = sqlite::stamp(&path);
        let known = self.sources.iter().position(|source| source.path == path);
        if known.is_some_and(|index| self.sources[index].stamp == stamp) {
            return false;
        }
        let Ok(data) = sqlite::read_any(&path, read) else {
            return false;
        };
        let source = Source { path, stamp, data };
        match known {
            Some(index) => self.sources[index] = source,
            None => self.sources.push(source),
        }
        true
    }
}

/// `/clear` などで会話が変わっても、チャットの名前は同じ。前の会話にも、その名前を使う。
fn read_chats(db: &Connection) -> rusqlite::Result<OrcaData> {
    let mut query = db.prepare(
        "SELECT session_id, json_extract(record_json, '$.conversationName')
         FROM agent_session_records WHERE json_valid(record_json)",
    )?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let names: HashMap<String, Option<String>> = rows.collect::<rusqlite::Result<_>>()?;

    let mut data = OrcaData::default();
    let mut add = |sql: &str| -> rusqlite::Result<()> {
        let mut query = db.prepare(sql)?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        for row in rows {
            let (chat, native): (String, Option<String>) = row?;
            let Some(native) = native else { continue };
            if let Some(Some(name)) = names.get(&chat) {
                data.names.insert(native.clone(), name.clone());
            }
            data.sessions.insert(native);
        }
        Ok(())
    };
    // 後から加わった表なので、なくても、ほかの情報は使う。
    let _ = add("SELECT session_id, native_id FROM agent_session_past_conversations");
    add(
        "SELECT chat.session_id, coalesce(json_extract(link.value, '$.handle.nativeId'),
                json_extract(link.value, '$.handle.sessionId'),
                json_extract(link.value, '$.handle.threadId'))
         FROM agent_session_records chat, json_each(chat.record_json, '$.providerHandleChain') link
         WHERE json_valid(chat.record_json)",
    )?;
    Ok(data)
}

/// ほかの PC で動かしたものも記録されるが、この PC の会話とは ID が重ならない。
fn read_terminals(db: &Connection) -> rusqlite::Result<OrcaData> {
    let mut query = db.prepare("SELECT provider_session_id FROM provider_links")?;
    let rows = query.query_map([], |row| row.get(0))?;
    Ok(OrcaData {
        names: HashMap::new(),
        sessions: rows.collect::<rusqlite::Result<_>>()?,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;

    fn create(home: &Path) -> (Connection, Connection) {
        fs::create_dir_all(home.join("agent-hooks")).unwrap();
        let chats = Connection::open(home.join(CHATS)).unwrap();
        chats
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE agent_session_records (session_id TEXT, record_json TEXT);",
            )
            .unwrap();
        let terminals = Connection::open(home.join(TERMINALS)).unwrap();
        terminals
            .execute_batch("CREATE TABLE provider_links (agent TEXT, provider_session_id TEXT);")
            .unwrap();
        (chats, terminals)
    }

    fn chat(db: &Connection, id: &str, name: Option<&str>, handles: &[serde_json::Value]) {
        let links: Vec<_> = handles.iter().map(|one| json!({"handle": one})).collect();
        let record = json!({"conversationName": name, "providerHandleChain": links});
        db.execute(
            "INSERT INTO agent_session_records VALUES (?1, ?2)",
            [id, &record.to_string()],
        )
        .unwrap();
    }

    fn ids(data: &OrcaData) -> Vec<&str> {
        let mut ids: Vec<_> = data.sessions.iter().map(String::as_str).collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn chats_have_names_and_terminals_only_ids() {
        let dir = tempfile::tempdir().unwrap();
        let (chats, terminals) = create(dir.path());
        chat(
            &chats,
            "o1",
            Some("一覧"),
            &[json!({"sessionId": "c1"}), json!({"sessionId": "c2"})],
        );
        chat(&chats, "o2", None, &[json!({"threadId": "x1"})]);
        chat(&chats, "o3", Some("始めたばかり"), &[]);
        let broken = "INSERT INTO agent_session_records VALUES ('o4', '{')";
        chats.execute(broken, []).unwrap();
        terminals
            .execute("INSERT INTO provider_links VALUES ('codex', 'x2')", [])
            .unwrap();

        let homes = [dir.path().to_owned(), dir.path().join("missing")];
        let mut reader = OrcaReader::default();
        let data = reader.refresh(&homes);
        assert_eq!(ids(data), ["c1", "c2", "x1", "x2"]);
        let name = |id: &str| data.names.get(id).map(String::as_str);
        assert_eq!((name("c1"), name("c2")), (Some("一覧"), Some("一覧")));
        assert_eq!((name("x1"), name("x2")), (None, None));

        // `/clear` の前の会話は、別の表に残る。
        chats
            .execute_batch(
                "CREATE TABLE agent_session_past_conversations (session_id TEXT, provider TEXT, native_id TEXT);
                 INSERT INTO agent_session_past_conversations VALUES ('o1', 'claude', 'c0');",
            )
            .unwrap();
        let data = reader.refresh(&homes);
        assert_eq!(data.names.get("c0").map(String::as_str), Some("一覧"));

        // 知らない形に変わったら、最後に読めた内容を使う。
        let renamed = "ALTER TABLE agent_session_records RENAME TO records";
        chats.execute(renamed, []).unwrap();
        assert_eq!(ids(reader.refresh(&homes)), ["c0", "c1", "c2", "x1", "x2"]);
    }

    #[test]
    fn programs_of_orca_are_told_from_the_screen_reader() {
        let is_own = |args: &[&str]| {
            is_orca(&ProcessInfo {
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                ..ProcessInfo::default()
            })
        };
        for program in [
            "/Applications/Orca.app/Contents/MacOS/Orca",
            "/Applications/Orca Beta.app/Contents/MacOS/Orca Beta",
            "/home/me/.local/share/orca-server/versions/1.0.0/runtimes/node/bin/node",
            "/opt/orcad/bin/orca-terminal-host",
        ] {
            assert!(is_own(&[program]), "{program}");
        }
        assert!(!is_own(&["/usr/bin/orca"]));
        assert!(!is_own(&["/usr/bin/node", "/w/orca-server/main.js"]));
        assert!(!is_own(&[]));
    }
}
