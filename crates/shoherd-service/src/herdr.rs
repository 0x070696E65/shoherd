//! Herdr（端末でエージェントを並べて動かすツール）の画面を手前に出す。
//!
//! 使うのは、公開されているソケットの API だけ。画面の内容は読まない。

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use std::{env, fs};

use serde_json::{Value, json};
use shoherd_adapters::{ProcessInfo, ProcessTable};

use crate::open::app_of;

const TIMEOUT: Duration = Duration::from_secs(1);
const MAX_REPLY: u64 = 4 << 20;

/// 端末を動かしているプロセスか。`herdr-core` は、画面とは別に入れる新しいサーバー。
pub fn is_herdr(process: &ProcessInfo) -> bool {
    matches!(process.name.as_str(), "herdr" | "herdr-core")
}

/// Herdr の画面を出しているターミナル。
///
/// エージェントの親は常駐するサーバーなので、つなぎ直した後は、親をたどっても着かない。
/// 代わりに全プロセスから名前で探すので、エージェントが偽物を動かしていることもありうる。
/// 知らないアプリを開いてしまわないよう、`is_installed` のものに限る。
pub fn terminal(table: &ProcessTable) -> Option<PathBuf> {
    let mut clients: Vec<_> = table
        .iter()
        .filter(|process| is_herdr(process))
        .filter(|process| !process.args.iter().any(|arg| arg == "server"))
        .collect();
    clients.sort_by_key(|process| -process.started_at);
    clients
        .into_iter()
        .filter_map(|client| table.ancestors(client.pid).into_iter().find_map(app_of))
        .find(|app| is_installed(app, env::home_dir().as_deref()))
}

/// 利用者がアプリを入れる場所にあるか。
fn is_installed(app: &Path, home: Option<&Path>) -> bool {
    let places = ["/Applications", "/System/Applications"].map(PathBuf::from);
    let own = home.map(|home| home.join("Applications"));
    let is_plain = !app.components().any(|part| part == Component::ParentDir);
    is_plain
        && places
            .iter()
            .chain(&own)
            .any(|place| app.starts_with(place))
}

/// `pids` のどれかが動いている画面に切り替える。
pub fn focus(pids: &[u32]) -> io::Result<()> {
    let home = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(env::home_dir()?.join(".config")))
        .ok_or(io::ErrorKind::NotFound)?;
    // 1つのサーバーが応じなくても、残りを調べる。
    let found = sockets(&home.join("herdr"))
        .into_iter()
        .find_map(|socket| Some((pane_of(&socket, pids)?, socket)));
    let (pane, socket) = found.ok_or(io::ErrorKind::NotFound)?;
    show(&socket, &pane)
}

/// `agent.focus` は、Herdr がエージェントと認識しないもの（Grok など）では失敗する。
fn show(socket: &Path, pane: &str) -> io::Result<()> {
    call(socket, "pane.focus", &json!({ "pane_id": pane })).map(drop)
}

/// 既定のものと、名前を付けて分けたもの。
fn sockets(home: &Path) -> Vec<PathBuf> {
    let named = fs::read_dir(home.join("sessions")).into_iter().flatten();
    let folders = named.flatten().map(|entry| entry.path());
    std::iter::once(home.to_owned())
        .chain(folders)
        .map(|folder| folder.join("herdr.sock"))
        .filter(|socket| socket.exists())
        .collect()
}

fn pane_of(socket: &Path, pids: &[u32]) -> Option<String> {
    let list = call(socket, "pane.list", &json!({})).ok()?;
    let mut panes = list["panes"].as_array()?.iter();
    panes.find_map(|pane| {
        let id = pane["pane_id"].as_str()?;
        let reply = call(socket, "pane.process_info", &json!({ "pane_id": id })).ok()?;
        let shell = reply["process_info"]["shell_pid"].as_u64()?;
        pids.iter()
            .any(|pid| u64::from(*pid) == shell)
            .then(|| id.to_owned())
    })
}

fn call(socket: &Path, method: &str, params: &Value) -> io::Result<Value> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let request = json!({ "id": "shoherd", "method": method, "params": params });
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut line = String::new();
    BufReader::new(stream.take(MAX_REPLY)).read_line(&mut line)?;
    let mut reply: Value = serde_json::from_str(&line)?;
    match reply.get_mut("result") {
        Some(result) => Ok(result.take()),
        None => Err(io::Error::other(format!("Herdr: {}", reply["error"]))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    /// 決まった返事をするだけの、偽の Herdr。
    fn serve(socket: &Path, replies: Vec<&'static str>) -> thread::JoinHandle<Vec<Value>> {
        let listener = UnixListener::bind(socket).unwrap();
        thread::spawn(move || {
            let answer = |reply: &str| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                stream.write_all(format!("{reply}\n").as_bytes()).unwrap();
                serde_json::from_str(&line).unwrap()
            };
            replies.into_iter().map(answer).collect()
        })
    }

    #[test]
    fn the_pane_is_found_by_the_shell_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("herdr.sock");
        let server = serve(
            &socket,
            vec![
                r#"{"result":{"panes":[{"pane_id":"w1:p1"},{"pane_id":"w1:p2"}]}}"#,
                r#"{"result":{"process_info":{"shell_pid":10}}}"#,
                r#"{"result":{"process_info":{"shell_pid":20}}}"#,
                r#"{"error":{"code":"pane_not_found"}}"#,
            ],
        );
        assert_eq!(pane_of(&socket, &[30, 20, 1]), Some("w1:p2".into()));
        assert!(show(&socket, "w1:p2").is_err());
        let asked = server.join().unwrap();
        assert_eq!(asked[2]["params"]["pane_id"], "w1:p2");
        assert_eq!(asked[3]["method"], "pane.focus");
        assert_eq!(asked[3]["params"]["pane_id"], "w1:p2");
    }

    #[test]
    fn only_a_terminal_in_a_usual_place_is_opened() {
        let process = |pid, parent, name: &str, program: &str, started_at| ProcessInfo {
            pid,
            parent: Some(parent),
            name: name.into(),
            args: vec![program.into()],
            started_at,
            ..ProcessInfo::default()
        };
        let real = "/Applications/Ghostty.app/Contents/MacOS/ghostty";
        let mut processes = vec![
            process(10, 1, "ghostty", real, 0),
            process(11, 10, "herdr", "herdr", 1),
        ];
        // 後から始まった、エージェントの作った偽物。
        for (pid, fake) in [
            (20, "/tmp/a.app/Contents/MacOS/a"),
            (30, "/Applications/../tmp/a.app/Contents/MacOS/a"),
        ] {
            processes.push(process(pid, 1, "a", fake, 2));
            processes.push(process(pid + 1, pid, "herdr", "herdr", 3));
        }
        let found = terminal(&ProcessTable::new(processes));
        assert_eq!(found, Some("/Applications/Ghostty.app".into()));

        let home = Some(Path::new("/Users/me"));
        assert!(is_installed(
            Path::new("/Users/me/Applications/A.app"),
            home
        ));
        assert!(!is_installed(Path::new("/Users/me/work/A.app"), home));
    }

    #[test]
    fn a_stopped_server_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("herdr.sock");
        drop(UnixListener::bind(&socket).unwrap());
        assert_eq!(sockets(dir.path()), std::slice::from_ref(&socket));
        assert_eq!(pane_of(&socket, &[1]), None);
    }
}
