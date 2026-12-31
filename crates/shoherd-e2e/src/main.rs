//! 匿名のデータで画面を動かすサーバー。Tauri の受け渡しの代わりに HTTP を使う。
//!
//! 一時フォルダのデータと偽の実行部品だけを使い、本物のプロセスやゴミ箱には触れない。

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use shoherd_e2e::scenario;
use shoherd_e2e::world::{MINUTE, World, claude, now};
use shoherd_service::{Request, Service};

/// アプリの CSP（tauri.conf.json）と同じ制限で動かす。
const CSP: &str = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'";

struct App {
    world: World,
    service: Mutex<Arc<Service>>,
    /// 定期の監視と、外で起きることを、同時に動かさない。監視が見つけた完了の音を鳴らし終える前に、
    /// `control` が状態を返すのを防ぐ。
    stepping: Mutex<()>,
    read_only: bool,
    language: String,
    dist: PathBuf,
    token: String,
    host: String,
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let at = args.iter().position(|arg| arg == name)?;
        args.get(at + 1).cloned()
    };
    let port = option("--port").unwrap_or_else(|| "0".into());
    let listener = TcpListener::bind(format!("127.0.0.1:{port}"))?;
    let host = listener.local_addr()?.to_string();

    let dir = tempfile::tempdir()?;
    let world = World::new(dir.path())?;
    let _scenario = scenario::build(&world);
    let read_only = args.iter().any(|arg| arg == "--read-only");
    let language = option("--language").unwrap_or_else(|| "ja-JP".into());
    let app = Arc::new(App {
        service: Mutex::new(Arc::new(service(&world, &language, read_only))),
        stepping: Mutex::new(()),
        token: token()?,
        dist: option("--dist")
            .map_or_else(|| "apps/desktop/dist".into(), PathBuf::from)
            .canonicalize()?,
        world,
        read_only,
        language,
        host,
    });

    let looping = app.clone();
    thread::spawn(move || {
        loop {
            {
                let _stepping = looping.stepping.lock().unwrap();
                looping.service().step();
            }
            thread::sleep(Duration::from_millis(500));
        }
    });

    println!(
        "{}",
        json!({"url": format!("http://{}/", app.host), "token": app.token})
    );
    // 起動した側が終わったら、一時フォルダを片付けて終わる。
    let closing = args.iter().any(|arg| arg == "--until-stdin-closes");
    if closing {
        thread::spawn(move || accept(&listener, &app));
        io::copy(&mut io::stdin(), &mut io::sink())?;
        return Ok(());
    }
    accept(&listener, &app);
    Ok(())
}

fn accept(listener: &TcpListener, app: &Arc<App>) {
    for stream in listener.incoming().flatten() {
        let app = app.clone();
        thread::spawn(move || {
            let _ = app.serve(&stream);
        });
    }
}

fn service(world: &World, language: &str, read_only: bool) -> Service {
    world.service(language, Duration::from_millis(1500), read_only)
}

/// ほかのプログラムやページから操作させないための合言葉。
fn token() -> io::Result<String> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

struct Call {
    method: String,
    path: String,
    host: String,
    token: String,
    body: Vec<u8>,
}

fn read(stream: &TcpStream) -> io::Result<Call> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut words = line.split(' ');
    let mut word = || words.next().unwrap_or_default().to_owned();
    let mut call = Call {
        method: word(),
        path: word(),
        host: String::new(),
        token: String::new(),
        body: Vec::new(),
    };
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or_default();
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "host" => call.host = value.into(),
            "x-token" => call.token = value.into(),
            "content-length" => {
                call.body = vec![0; value.parse::<usize>().unwrap_or(0).min(1 << 20)]
            }
            _ => {}
        }
    }
    reader.read_exact(&mut call.body)?;
    Ok(call)
}

impl App {
    fn service(&self) -> Arc<Service> {
        self.service.lock().unwrap().clone()
    }

    fn serve(&self, stream: &TcpStream) -> io::Result<()> {
        let call = read(stream)?;
        if call.host != self.host {
            return respond(stream, 403, "text/plain", b"");
        }
        if call.method == "GET" {
            return self.file(stream, &call.path);
        }
        if call.token != self.token {
            return respond(stream, 403, "text/plain", b"");
        }
        let body: Value = serde_json::from_slice(&call.body).unwrap_or_default();
        let reply = match call.path.as_str() {
            "/call" => match serde_json::from_value::<Request>(body) {
                Ok(request) => match self.service().handle(request) {
                    Ok(value) => json!({"ok": value}),
                    Err(error) => json!({"error": error}),
                },
                Err(error) => json!({"error": error.to_string()}),
            },
            "/control" => self.control(&body),
            _ => return respond(stream, 404, "text/plain", b""),
        };
        respond(
            stream,
            200,
            "application/json",
            reply.to_string().as_bytes(),
        )
    }

    fn file(&self, stream: &TcpStream, path: &str) -> io::Result<()> {
        // ブラウザが自動で取りに来る。アプリの画面には無い。
        if path == "/favicon.ico" {
            return respond(stream, 204, "text/plain", b"");
        }
        let name = path.trim_start_matches('/');
        let name = if name.is_empty() { "index.html" } else { name };
        let found = self
            .dist
            .join(name)
            .canonicalize()
            .ok()
            .filter(|found| found.starts_with(&self.dist));
        let Some(found) = found else {
            return respond(stream, 404, "text/plain", b"");
        };
        respond(stream, 200, kind(&found), &fs::read(found)?)
    }

    /// 外で起きることを起こす。
    fn control(&self, body: &Value) -> Value {
        let _stepping = self.stepping.lock().unwrap();
        let world = &self.world;
        let session = body["session"].as_str().unwrap_or("run");
        let log = |repo: &str| world.claude_log(&world.root.join("work").join(repo), session);
        let repo = body["repo"].as_str().unwrap_or("web-ui");
        match body["do"].as_str().unwrap_or_default() {
            "complete" => world.reply(&log(repo), "直しました。"),
            "prompt" => {
                let cwd = world.root.join("work").join(repo);
                let line = claude::prompt(0, &cwd, session, "続けて");
                world.append(&log(repo), &[line], 0);
            }
            "add" => {
                let cwd = world.repo(repo);
                let mut start = claude::prompt(MINUTE, &cwd, session, "新しい作業");
                if let Some(entrypoint) = body.get("entrypoint") {
                    start["entrypoint"] = entrypoint.clone();
                }
                let lines = [
                    start,
                    claude::call(0, "Read", &json!({"file_path": "a.ts"})),
                ];
                world.append(&log(repo), &lines, 0);
                let pid = 900;
                world.run_claude(pid, session, now() - 2 * MINUTE);
            }
            "stubborn" => {
                let pid = u32::try_from(body["pid"].as_u64().unwrap_or(0)).unwrap_or(0);
                world.fake.state().stubborn.insert(pid);
            }
            "answer" => world.fake.state().answer = Some(body["answer"].clone()),
            // 一時フォルダの中のフォルダを選んだことにする。
            "pick" => {
                let folder = body["folder"].as_str().unwrap_or_default();
                world.fake.state().picked = Some(world.root.join(folder));
            }
            // 使っている、別のアカウントの保存先を作る。
            "account" => {
                let folder = body["folder"].as_str().unwrap_or_default();
                let _ = fs::create_dir_all(world.root.join(folder).join("projects"));
            }
            // ブラウザでのログインが終わる。
            "login" => world.fake.state().login_result = body["success"].as_bool(),
            "front" => {
                let front = body["app"].as_str().map(str::to_owned);
                world.fake.state().frontmost = front;
            }
            // 入っていなかったツールとアプリを、すべて入れる。
            "install" => world.fake.state().has_all = true,
            "cannot-register" => world.fake.state().cannot_register = true,
            "cannot-open" => world.fake.state().cannot_open = true,
            "traffic" => scenario::traffic(world, body["past"].as_i64().unwrap_or(0)),
            "request" => scenario::request(world),
            "made" => scenario::made(world),
            // 配布元に新しい版が出る。`stuck` なら、入れ替えが途中で止まる。
            "release" => {
                let updates = &mut world.fake.state().updates;
                updates.server = body["version"].as_str().map(str::to_owned);
                updates.is_offline = body["offline"].as_bool().unwrap_or(false);
                updates.is_stuck = body["stuck"].as_bool().unwrap_or(false);
                updates.cannot_install = body["broken"].as_bool().unwrap_or(false);
            }
            // アプリが自動で調べる。
            "check-update" => {
                let _ = self.service().check_update();
            }
            // 設定と監視対象外が、起動し直しても残ることを確かめる。
            "restart" => {
                let next = service(world, &self.language, self.read_only);
                *self.service.lock().unwrap() = Arc::new(next);
            }
            "state" => {}
            other => return json!({"error": other}),
        }
        self.service().step();
        let state = world.fake.state();
        json!({
            "signals": state.signals,
            "trashed": state.trashed,
            "opened": state.opened.iter().map(|one| format!("{one:?}")).collect::<Vec<_>>(),
            "notified": state.notified,
            "sounds": state.sounds,
            "soundFile": state.sound_file.as_ref().and_then(|file| file.file_name()?.to_str().map(str::to_owned)),
            "asked": state.asked,
            "askedTo": state.asked_to.as_ref().map(|(tool, choice)| {
                json!([tool.harness, tool.home, choice.model, choice.effort])
            }),
            "logins": state.logins.iter().map(|tool| json!([tool.harness, tool.home])).collect::<Vec<_>>(),
            "waitingLogins": state.waiting_logins,
            "loginCodes": state.login_codes,
            "registered": state.registered,
            "root": world.root,
            "trayIcon": state.tray.as_ref().and_then(|tray| tray.icon.as_ref().map(|icon| icon.title())),
            "tray": state.tray.as_ref().map(|tray| &tray.summary),
            "trayUpdate": state.tray.as_ref().and_then(|tray| tray.update.as_ref().map(|one| &one.text)),
            "restarts": state.updates.restarts,
        })
    }
}

fn kind(path: &Path) -> &'static str {
    match path.extension().and_then(|kind| kind.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn respond(mut stream: &TcpStream, status: u16, kind: &str, body: &[u8]) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} \r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Content-Security-Policy: {CSP}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}
