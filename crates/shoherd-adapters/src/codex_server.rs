//! Codex の CLI が裏で動かすサーバーに、許可か答えを待っている会話を聞く。
//!
//! 会話ログには、許可を求めたことが書かれない。サーバーは `$CODEX_HOME/app-server-control/` のソケットで
//! WebSocket を受け付ける。使うのは、会話を読み込まず、何も変えない `thread/loaded/list` と
//! `thread/read` だけ。

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use shoherd_core::Millis;

const SOCKET: &str = "app-server-control/app-server-control.sock";
/// 監視を待たせないための上限。ふだんは数ミリ秒で返る
const TIMEOUT: Duration = Duration::from_millis(500);
/// 応じなかったサーバーに、もう一度聞くまでの時間
const RETRY: Millis = 60_000;
const MAX_REPLY: u64 = 8 << 20;
/// 1回に調べる会話の数の上限
const THREADS: usize = 100;

#[derive(Debug, Default)]
pub struct CodexServers {
    /// 応じなかったサーバーと、その時刻
    failed: HashMap<PathBuf, Millis>,
}

impl CodexServers {
    /// サーバーが動かしている会話の ID と、許可か答えを待っているか。
    ///
    /// サブエージェントが待っていれば、その親も待っているとする。
    pub fn asking<'a>(
        &mut self,
        homes: impl Iterator<Item = &'a Path>,
        now: Millis,
    ) -> HashMap<String, bool> {
        let mut found = HashMap::new();
        for socket in homes.map(|home| home.join(SOCKET)) {
            let is_resting = |at: &Millis| (0..RETRY).contains(&(now - at));
            if self.failed.get(&socket).is_some_and(is_resting) || !socket.exists() {
                continue;
            }
            match Client::connect(&socket).and_then(|mut client| client.asking()) {
                Ok(asking) => {
                    self.failed.remove(&socket);
                    found.extend(asking);
                }
                Err(_) => {
                    self.failed.insert(socket, now);
                }
            }
        }
        found
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    id: String,
    parent_thread_id: Option<String>,
    status: ThreadStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadStatus {
    #[serde(default)]
    active_flags: Vec<String>,
}

impl Thread {
    fn is_asking(&self) -> bool {
        let asks = |flag: &String| flag == "waitingOnApproval" || flag == "waitingOnUserInput";
        self.status.active_flags.iter().any(asks)
    }
}

/// 会話ごとに、自分かその下のサブエージェントが待っているか。
fn answers(threads: Vec<Thread>) -> HashMap<String, bool> {
    let parents: HashMap<_, _> = threads
        .iter()
        .filter_map(|thread| Some((thread.id.clone(), thread.parent_thread_id.clone()?)))
        .collect();
    let mut found: HashMap<_, _> = threads.iter().map(|one| (one.id.clone(), false)).collect();
    for thread in threads.into_iter().filter(Thread::is_asking) {
        let mut id = Some(thread.id);
        // もう待っていると分かった会話の上は、たどり終えている。親が輪になっていても、ここで終わる。
        while let Some(one) = id.filter(|id| found.get(id) != Some(&true)) {
            id = parents.get(&one).cloned();
            found.insert(one, true);
        }
    }
    found
}

struct Client {
    stream: UnixStream,
    reader: BufReader<io::Take<UnixStream>>,
    last_id: usize,
}

impl Client {
    fn connect(socket: &Path) -> io::Result<Self> {
        // ソケットの場所には長さの上限がある。Codex は、短い場所に置いてリンクを張る。
        let place = fs::read_link(socket).unwrap_or_else(|_| socket.to_owned());
        let mut stream = UnixStream::connect(place)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        // 鍵は、間にある中継が古い返事を使い回すのを防ぐもの。ここでは中継がないので、決まった値でよい。
        stream.write_all(
            b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
              Sec-WebSocket-Key: c2hvaGVyZC1zaG9oZXJkLQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
        )?;
        let mut client = Self {
            reader: BufReader::new(stream.try_clone()?.take(MAX_REPLY)),
            stream,
            last_id: 0,
        };
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(client.bytes::<1>()?[0]);
        }
        if !head.starts_with(b"HTTP/1.1 101") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let version = env!("CARGO_PKG_VERSION");
        let info = json!({ "clientInfo": { "name": "shoherd", "version": version } });
        client.call("initialize", &[info])?;
        client.send(&json!({ "method": "initialized" }))?;
        Ok(client)
    }

    fn asking(&mut self) -> io::Result<HashMap<String, bool>> {
        let loaded = self.call("thread/loaded/list", &[json!({ "limit": THREADS })])?;
        let ids = loaded[0]["data"].as_array().cloned().unwrap_or_default();
        let read = |id: &Value| json!({ "threadId": id, "includeTurns": false });
        let params: Vec<_> = ids.iter().take(THREADS).map(read).collect();
        // 聞いている間に閉じた会話は、エラーになるので飛ばす。
        let replies = self.call("thread/read", &params)?;
        let threads: Vec<_> = replies
            .iter()
            .filter_map(|reply| Thread::deserialize(&reply["thread"]).ok())
            .collect();
        Ok(answers(threads))
    }

    /// 同じ種類の問い合わせをまとめて送り、返事を順に返す。エラーになったものは `null`
    fn call(&mut self, method: &str, params: &[Value]) -> io::Result<Vec<Value>> {
        let first = self.last_id + 1;
        for params in params {
            self.last_id += 1;
            self.send(&json!({ "id": self.last_id, "method": method, "params": params }))?;
        }
        let mut replies = vec![Value::Null; params.len()];
        let mut left = params.len();
        while left > 0 {
            let mut message: Value = serde_json::from_slice(&self.receive()?)?;
            // 返事の間に、会話の進み具合の知らせも届く。
            let index = message["id"]
                .as_u64()
                .filter(|_| message["method"].is_null());
            let index = index.and_then(|id| usize::try_from(id).ok()?.checked_sub(first));
            if let Some(reply) = index.and_then(|index| replies.get_mut(index)) {
                *reply = message["result"].take();
                left -= 1;
            }
        }
        Ok(replies)
    }

    fn send(&mut self, message: &Value) -> io::Result<()> {
        let body = message.to_string();
        let mut frame = vec![0x81];
        // 上の1ビットは、伏せる値を付けた印。0で伏せるので、本文は元のまま送れる。
        match u16::try_from(body.len()) {
            Ok(len) if len < 126 => frame.push(0x80 | body.len().to_le_bytes()[0]),
            Ok(len) => {
                frame.push(0x80 | 126);
                frame.extend(len.to_be_bytes());
            }
            Err(_) => return Err(io::ErrorKind::InvalidInput.into()),
        }
        frame.extend([0; 4]);
        frame.extend(body.as_bytes());
        self.stream.write_all(&frame)
    }

    /// 次の文。分けて送られたものは、つなげて返す。
    fn receive(&mut self) -> io::Result<Vec<u8>> {
        let mut message = Vec::new();
        loop {
            let [first, second] = self.bytes()?;
            let len = match second & 0x7f {
                126 => u64::from(u16::from_be_bytes(self.bytes()?)),
                127 => u64::from_be_bytes(self.bytes()?),
                len => u64::from(len),
            };
            let len = usize::try_from(len.min(MAX_REPLY)).map_err(io::Error::other)?;
            let mut body = vec![0; len];
            self.reader.read_exact(&mut body)?;
            match first & 0x0f {
                0 | 1 => message.extend(body),
                8 => return Err(io::ErrorKind::ConnectionAborted.into()),
                _ => continue,
            }
            if first & 0x80 != 0 {
                return Ok(message);
            }
        }
    }

    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.reader.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    /// 決まった会話を答える、偽のサーバー。1回つながるたびに `threads` の1つを使う。
    fn serve(home: &Path, threads: Vec<Vec<Value>>) -> thread::JoinHandle<Vec<String>> {
        let socket = home.join(SOCKET);
        fs::create_dir_all(socket.parent().unwrap()).unwrap();
        let listener = UnixListener::bind(socket).unwrap();
        thread::spawn(move || {
            let mut asked = Vec::new();
            for threads in threads {
                let (stream, _) = listener.accept().unwrap();
                asked.extend(answer(stream, &threads));
            }
            asked
        })
    }

    fn answer(mut stream: UnixStream, threads: &[Value]) -> Vec<String> {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            head.extend(byte);
        }
        stream
            .write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
            .unwrap();
        let mut asked = Vec::new();
        let mut start = [0; 2];
        while stream.read_exact(&mut start).is_ok() {
            let mut len = usize::from(start[1] & 0x7f);
            if len == 126 {
                let mut long = [0; 2];
                stream.read_exact(&mut long).unwrap();
                len = usize::from(u16::from_be_bytes(long));
            }
            let mut body = vec![0; 4 + len];
            stream.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body[4..]).unwrap();
            asked.push(request["method"].as_str().unwrap().to_owned());
            let result = match request["method"].as_str().unwrap() {
                "initialized" => continue,
                "thread/loaded/list" => {
                    json!({"data": threads.iter().map(|one| &one["id"]).collect::<Vec<_>>()})
                }
                "thread/read" => {
                    let is_it = |one: &&Value| one["id"] == request["params"]["threadId"];
                    json!({"thread": threads.iter().find(is_it)})
                }
                _ => json!({}),
            };
            // 知らせを挟み、返事は長い形で2つに分けて送る。
            let notice = br#"{"method":"thread/status/changed","params":{}}"#;
            let reply = json!({"id": request["id"], "result": result, "pad": " ".repeat(200)});
            let reply = reply.to_string();
            let (one, two) = reply.as_bytes().split_at(130);
            for (first, body) in [(0x81, &notice[..]), (0x01, one), (0x80, two)] {
                let len = u16::try_from(body.len()).unwrap().to_be_bytes();
                stream.write_all(&[first, 126, len[0], len[1]]).unwrap();
                stream.write_all(body).unwrap();
            }
        }
        asked
    }

    fn active(id: &str, parent: Option<&str>, flags: &[&str]) -> Value {
        json!({"id": id, "parentThreadId": parent, "status": {"type": "active", "activeFlags": flags}})
    }

    #[test]
    fn conversations_that_wait_for_the_user_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let first = vec![
            active("a", None, &["waitingOnApproval"]),
            active("b", None, &["waitingOnUserInput"]),
            active("c", None, &[]),
            json!({"id": "d", "status": {"type": "idle"}}),
            active("parent", None, &[]),
            active("child", Some("parent"), &["waitingOnApproval"]),
        ];
        let server = serve(dir.path(), vec![first, vec![]]);
        let mut servers = CodexServers::default();
        let mut ask = |now| servers.asking([dir.path()].into_iter(), now);
        let expected = [
            ("a", true),
            ("b", true),
            ("c", false),
            ("d", false),
            ("parent", true),
            ("child", true),
        ];
        assert_eq!(
            ask(0),
            expected.map(|(id, asks)| (id.to_owned(), asks)).into()
        );
        assert!(ask(1).is_empty());
        // 会話を変えたり、読み込ませたりすることは聞かない。
        let allowed = [
            "initialize",
            "initialized",
            "thread/loaded/list",
            "thread/read",
        ];
        let asked = server.join().unwrap();
        assert!(asked.iter().all(|method| allowed.contains(&&**method)));
    }

    #[test]
    fn a_server_that_does_not_answer_is_left_alone_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let mut servers = CodexServers::default();
        assert!(servers.asking([dir.path()].into_iter(), 0).is_empty());
        assert!(servers.failed.is_empty());

        let socket = dir.path().join(SOCKET);
        fs::create_dir_all(socket.parent().unwrap()).unwrap();
        // 止まったサーバーのソケットは、ファイルだけが残る。
        drop(UnixListener::bind(&socket).unwrap());
        assert!(servers.asking([dir.path()].into_iter(), 0).is_empty());
        assert_eq!(servers.failed[&socket], 0);
        fs::remove_file(&socket).unwrap();
        let server = serve(
            dir.path(),
            vec![vec![active("a", None, &["waitingOnApproval"])]],
        );
        assert!(servers.asking([dir.path()].into_iter(), 1_000).is_empty());
        assert_eq!(servers.asking([dir.path()].into_iter(), RETRY).len(), 1);
        server.join().unwrap();
    }
}
