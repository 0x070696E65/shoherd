//! 元のツール、フォルダ、ターミナルを開く。

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use shoherd_adapters::{ProcessInfo, ProcessTable};
use shoherd_core::{Harness, Origin, Session};

use crate::processes::viewer_of;
use crate::service::lock;
use crate::{herdr, resume, which};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    Url(String),
    /// Herdr の画面のうち、このどれかのプロセスが動いているもの
    HerdrPane(Vec<u32>),
    /// macOS のバンドル ID
    App(&'static str),
    /// `.app` の場所
    AppAt(PathBuf),
    /// ファイルマネージャーで、選んだ状態にする
    Reveal(PathBuf),
    Folder(PathBuf),
    Terminal(PathBuf),
    /// ターミナルを開き、そのフォルダでコマンドを動かす
    Run {
        folder: PathBuf,
        command: Vec<String>,
    },
    /// 開発用のエディタで、フォルダを開く
    Editor(PathBuf),
    /// 既定のテキストエディタで、ファイルを開く
    Text(PathBuf),
}

/// 画面から選べる開き方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpenWith {
    Files,
    Terminal,
    Editor,
}

const SITE: &str = "https://shoherd.pages.dev";

/// 画面から開くページ。行き先の名前だけを受け取り、好きな URL は開かせない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Link {
    Site,
    Privacy,
    Github,
    X,
    License,
    // ここから下は、入っていないツールのダウンロードの案内。名前は `Harness` と `Origin` に揃える。
    ClaudeCode,
    Codex,
    Agy,
    Grok,
    #[serde(rename = "opencode")]
    OpenCode,
    ChatGpt,
    Antigravity,
    T3Code,
    Orca,
    Cmux,
    Herdr,
}

impl Link {
    /// 公式サイトは、アプリと同じ `language` のページを開く。プライバシーポリシーは英語と日本語だけにある。
    pub fn url(self, language: &str) -> String {
        let url = match self {
            Self::Site if language != "en" => {
                return format!("{SITE}/{}/", language.to_ascii_lowercase());
            }
            Self::Site => SITE,
            Self::Privacy if language == "ja" => "https://shoherd.pages.dev/ja/privacy",
            Self::Privacy => "https://shoherd.pages.dev/privacy",
            Self::Github => "https://github.com/hukusuke1007/shoherd",
            Self::X => "https://x.com/hobbydevelop",
            Self::License => "https://github.com/hukusuke1007/shoherd/blob/main/LICENSE",
            Self::ClaudeCode => "https://code.claude.com/docs/en/setup",
            Self::Codex => "https://learn.chatgpt.com/docs/codex/cli",
            Self::Agy | Self::Antigravity => "https://antigravity.google/download",
            Self::Grok => "https://docs.grok.com/build/overview",
            Self::OpenCode => "https://opencode.ai/docs",
            Self::ChatGpt => "https://learn.chatgpt.com/docs/app",
            Self::T3Code => "https://t3.codes/download",
            Self::Orca => "https://orca.dev/download",
            Self::Cmux => "https://cmux.com/docs/getting-started",
            // デスクトップ版でなく、ターミナルで動くものの案内。
            Self::Herdr => "https://herdr.dev/docs/install",
        };
        url.into()
    }
}

/// 容量の画面の行のうち、どこを開くか。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskPlace {
    /// 行に表示しているパス
    Shown,
    /// データの保存先
    Storage,
    /// 内訳の1つ。値はその名前。エージェントが作ったフォルダでは、その中の場所
    Part(String),
}

impl OpenWith {
    pub fn destination(self, path: &Path) -> Destination {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        match self {
            Self::Files if path.is_dir() && !is_package(path) => {
                Destination::Folder(path.to_owned())
            }
            Self::Files => Destination::Reveal(path.to_owned()),
            Self::Terminal => Destination::Terminal(folder.to_owned()),
            Self::Editor if path.is_file() => Destination::Text(path.to_owned()),
            Self::Editor => Destination::Editor(path.to_owned()),
        }
    }
}

/// 開くと、中身が見えずにアプリとして起動しうるフォルダ（`A.app` など）か。
fn is_package(folder: &Path) -> bool {
    folder.extension().is_some() || folder.join("Contents").exists()
}

/// アプリを開く処理。テストでは記録するだけのものに差し替える。
pub trait Opener: Send + Sync {
    fn open(&self, destination: &Destination) -> io::Result<()>;
}

/// ツールのデスクトップアプリの、macOS のバンドル ID。
pub const fn bundle_id(origin: Origin) -> Option<&'static str> {
    match origin {
        Origin::T3Code => Some("com.t3tools.t3code"),
        Origin::Orca => Some("com.stablyai.orca"),
        Origin::Cmux => Some("com.cmuxterm.app"),
        Origin::VsCode => Some("com.microsoft.VSCode"),
        Origin::ChatGpt => Some("com.openai.codex"),
        Origin::Antigravity => Some("com.google.antigravity"),
        Origin::ClaudeCli
        | Origin::CodexCli
        | Origin::AgyCli
        | Origin::GrokCli
        | Origin::OpenCodeCli
        | Origin::Herdr
        | Origin::Unknown => None,
    }
}

/// セッションを始めたツール。分からなければ `None`
pub fn origin_app(session: &Session, table: Option<&ProcessTable>) -> Option<Destination> {
    // 動いていれば、実際に起動しているアプリを使う。ベータ版などはバンドル ID が違う。
    let running = table.and_then(|table| {
        // 続きから開いただけの Codex は、次に書くまで会話と結び付かない。
        let opened = || opened_with(&session.session_id, table);
        let pid = match session.harness {
            Harness::OpenCode => opened().or_else(|| viewer(session, table)),
            _ => session.process.pid.or_else(opened),
        };
        pid.and_then(|pid| table.ancestors(pid).into_iter().find_map(app_of))
            .or_else(|| {
                let is_herdr = session.origin == Origin::Herdr;
                is_herdr.then(|| herdr::terminal(table)).flatten()
            })
    });
    running
        .map(Destination::AppAt)
        .or(bundle_id(session.origin).map(Destination::App))
}

/// OpenCode の会話を見ている画面。
pub fn viewer(session: &Session, table: &ProcessTable) -> Option<u32> {
    let cwd = session.cwd.as_deref();
    let viewer = viewer_of(session.harness, cwd, session.last_io, table);
    viewer.map(|process| process.pid)
}

/// 引数で会話を指定して起動したプロセス。
///
/// `shoherd open <ID>` のように、会話を調べているだけの ShoHerd は除く。
pub fn opened_with(session_id: &str, table: &ProcessTable) -> Option<u32> {
    let has = |process: &&ProcessInfo| {
        process.name != "shoherd" && process.args.iter().any(|arg| arg == session_id)
    };
    table.iter().find(has).map(|process| process.pid)
}

/// `base` に、値を1つずつつないだ URL。
///
/// 値はログやほかのツールのデータから読むので、リンクの別の部分に化けないようにする。
pub fn link(base: &str, values: &[&str]) -> String {
    let mut url = base.to_owned();
    for value in values {
        url.push('/');
        push_escaped(&mut url, value.as_bytes());
    }
    url
}

fn push_escaped(url: &mut String, value: &[u8]) {
    for byte in value {
        if byte.is_ascii_alphanumeric() || b"-_".contains(byte) {
            url.push(char::from(*byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
}

/// `/Applications/A.app/Contents/MacOS/A` から `/Applications/A.app` を取り出す。
pub fn app_of(process: &ProcessInfo) -> Option<PathBuf> {
    let program = process.args.first()?;
    // 補助プロセスは、それを含む外側のアプリのものとして扱う。
    let end = program.find(".app/Contents/")? + ".app".len();
    let app = &program[..end];
    app.starts_with('/').then(|| PathBuf::from(app))
}

pub struct SystemOpener;

impl Opener for SystemOpener {
    fn open(&self, destination: &Destination) -> io::Result<()> {
        if let Destination::HerdrPane(pids) = destination {
            herdr::focus(pids)
        } else if cfg!(target_os = "macos") {
            open_on_mac(destination)
        } else {
            open_on_linux(destination)
        }
    }
}

/// Grok Build のデスクトップ版。Cursor から名前が変わったが、バンドル ID とマークは同じ。
pub(crate) const GROK_BUILD: &str = "com.todesktop.230313mzl4w4u92";

const EDITORS: [&str; 3] = ["com.microsoft.VSCode", GROK_BUILD, "dev.zed.Zed"];

/// 同じエディタの、Linux でのコマンド。Zed は、配り方によって名前が違う。
const EDITOR_COMMANDS: [&str; 5] = ["code", "codium", "cursor", "zed", "zeditor"];

fn open_on_mac(destination: &Destination) -> io::Result<()> {
    let open = || Command::new("/usr/bin/open");
    match destination {
        Destination::Url(url) => run(open().arg(url)),
        Destination::App(bundle) => run(open().args(["-b", bundle])),
        Destination::HerdrPane(_) => Err(io::Error::from(io::ErrorKind::Unsupported)),
        Destination::AppAt(path) => run(open().arg("-a").arg(path)),
        Destination::Reveal(path) => run(open().arg("-R").arg(path)),
        Destination::Folder(path) => run(open().args(["-a", "Finder"]).arg(path)),
        // フォルダを渡すと、ターミナルの設定にある起動時のコマンドで、別の場所へ移ることがある。
        Destination::Terminal(path) => run_on_mac(path, &[]),
        Destination::Run { folder, command } => run_on_mac(folder, command),
        // 種類ごとの既定のアプリでは、`.command` などが実行されてしまう。
        Destination::Text(path) => run(open().arg("-t").arg(path)),
        // 入っているものが見つかるまで順に試す。
        Destination::Editor(path) => first_success(
            EDITORS
                .iter()
                .map(|bundle| run(open().args(["-b", bundle]).arg(path))),
        ),
    }
}

#[cfg(target_os = "macos")]
fn run_on_mac(folder: &Path, command: &[String]) -> io::Result<()> {
    resume::with_script(folder, command, |script| {
        run(Command::new("/usr/bin/open")
            .args(["-a", "Terminal"])
            .arg(script))
    })
}

#[cfg(not(target_os = "macos"))]
fn run_on_mac(_: &Path, _: &[String]) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// 成功したところで止める。すべて失敗すれば最後の理由を返す。
fn first_success(attempts: impl Iterator<Item = io::Result<()>>) -> io::Result<()> {
    let mut last = Err(io::Error::from(io::ErrorKind::NotFound));
    for attempt in attempts {
        last = attempt;
        if last.is_ok() {
            break;
        }
    }
    last
}

fn open_on_linux(destination: &Destination) -> io::Result<()> {
    let open = |target: &std::ffi::OsStr| start(Command::new("xdg-open").arg(target));
    match destination {
        Destination::Url(url) => open(url.as_ref()),
        Destination::Reveal(path) => {
            reveal(path).or_else(|_| open(path.parent().unwrap_or(path).as_ref()))
        }
        Destination::Folder(path) => open(path.as_ref()),
        Destination::Terminal(path) => start(terminal(path).arg("-l")),
        Destination::Run { folder, command } => {
            start(terminal(folder).args(["-l", "-i", "-c", &resume::shell_line(command)]))
        }
        Destination::Editor(path) => {
            let mut installed = EDITOR_COMMANDS.iter().filter_map(|name| which(name));
            let editor = installed.next().ok_or(io::ErrorKind::NotFound)?;
            start(Command::new(editor).arg(path))
        }
        Destination::Text(path) => {
            let mut query = Command::new("xdg-mime");
            let app = query.args(["query", "default", "text/plain"]).output()?;
            let app = String::from_utf8_lossy(&app.stdout).trim().to_owned();
            if app.is_empty() {
                return Err(io::Error::from(io::ErrorKind::NotFound));
            }
            start(Command::new("gtk-launch").arg(app).arg(path))
        }
        Destination::App(_) | Destination::AppAt(_) | Destination::HerdrPane(_) => {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
    }
}

/// 標準のターミナルを開き、`folder` でシェルを動かす。引数は、シェルに渡るものを後から足す。
///
/// 動かすものを渡さないと、`folder` ではなくホームで開くターミナルがある。
fn terminal(folder: &Path) -> Command {
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let mut command = Command::new("x-terminal-emulator");
    command.current_dir(folder).arg("-e").arg(shell);
    command
}

/// ファイルマネージャーで、選んだ状態にする。
fn reveal(path: &Path) -> io::Result<()> {
    run(Command::new("gdbus")
        .args(["call", "--session", "--timeout", "5"])
        .args(["--dest", "org.freedesktop.FileManager1"])
        .args(["--object-path", "/org/freedesktop/FileManager1"])
        .args(["--method", "org.freedesktop.FileManager1.ShowItems"])
        .args([format!("['{}']", file_url(path)), String::new()]))
}

fn file_url(path: &Path) -> String {
    let mut url = "file://".to_owned();
    for name in path.iter().skip(1) {
        url.push('/');
        push_escaped(&mut url, name.as_encoded_bytes());
    }
    url
}

static OWN: Mutex<Vec<&str>> = Mutex::new(Vec::new());

/// 自分のためだけに決めた環境変数 `name` を、ここから開くアプリに引き継がない。
pub fn keep_own(name: &'static str) {
    lock(&OWN).push(name);
}

/// 開けないことが分かるまで待つ時間。
const START_LIMIT: Duration = Duration::from_secs(1);

/// 開いたアプリが終わるまで戻らないコマンドがあるため、すぐに失敗しないことだけを確かめる。
fn start(command: &mut Command) -> io::Result<()> {
    for name in lock(&OWN).iter() {
        command.env_remove(name);
    }
    let mut child = command.spawn()?;
    let limit = Instant::now() + START_LIMIT;
    while Instant::now() < limit {
        if let Some(status) = child.try_wait()? {
            let failed = || io::Error::other(format!("{:?}: {status}", command.get_program()));
            return status.success().then_some(()).ok_or_else(failed);
        }
        thread::sleep(Duration::from_millis(20));
    }
    // 待たないと、終わった後もプロセスの一覧に残る。
    thread::spawn(move || child.wait());
    Ok(())
}

fn run(command: &mut Command) -> io::Result<()> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    let reason = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(io::Error::other(reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_is_taken_from_the_program_path() {
        let app = |program: &str| {
            app_of(&ProcessInfo {
                args: vec![program.into()],
                ..ProcessInfo::default()
            })
        };
        assert_eq!(
            app("/Applications/A B.app/Contents/MacOS/A"),
            Some("/Applications/A B.app".into())
        );
        assert_eq!(
            app("/Applications/A.app/Contents/Frameworks/H.app/Contents/MacOS/H"),
            Some("/Applications/A.app".into())
        );
        assert_eq!(app("-zsh"), None);
        assert_eq!(app("x.app/Contents/MacOS/x"), None);
    }

    #[test]
    fn a_command_that_asks_about_a_conversation_does_not_have_it_open() {
        let process = |pid, name: &str, args: &[&str]| ProcessInfo {
            pid,
            name: name.into(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
            ..ProcessInfo::default()
        };
        let asking = process(1, "shoherd", &["shoherd", "open", "s1"]);
        let resumed = process(2, "claude", &["claude", "--resume", "s1"]);
        let table = ProcessTable::new(vec![asking.clone()]);
        assert_eq!(opened_with("s1", &table), None);
        let table = ProcessTable::new(vec![asking, resumed]);
        assert_eq!(opened_with("s1", &table), Some(2));
    }

    #[test]
    fn the_official_site_is_opened_in_the_language_of_the_app() {
        let site = |language| Link::Site.url(language);
        assert_eq!(site("en"), "https://shoherd.pages.dev");
        assert_eq!(site("ja"), "https://shoherd.pages.dev/ja/");
        assert_eq!(site("zh-Hant"), "https://shoherd.pages.dev/zh-hant/");
        let policy = |language| Link::Privacy.url(language);
        assert_eq!(policy("ja"), "https://shoherd.pages.dev/ja/privacy");
        assert_eq!(policy("ko"), "https://shoherd.pages.dev/privacy");
    }

    #[test]
    fn values_cannot_escape_from_a_link() {
        assert_eq!(
            link("t3code://threads", &["env-1", "thread:subagent:a"]),
            "t3code://threads/env-1/thread%3Asubagent%3Aa"
        );
        assert_eq!(
            link("codex://threads", &["../a?b#c"]),
            "codex://threads/%2E%2E%2Fa%3Fb%23c"
        );
    }

    #[test]
    fn a_path_cannot_escape_from_the_list_of_files_to_show() {
        assert_eq!(
            file_url(Path::new("/a b/it's 'x'], ['é")),
            "file:///a%20b/it%27s%20%27x%27%5D%2C%20%5B%27%C3%A9"
        );
    }

    /// 開けるアプリがない `xdg-open` は、すぐに失敗を返す。
    #[cfg(unix)]
    #[test]
    fn only_a_command_that_fails_at_once_is_a_failure() {
        let shell = |line: &str| start(Command::new("/bin/sh").args(["-c", line]));
        assert!(shell("exit 0").is_ok());
        assert!(shell("exit 4").is_err());
        assert!(shell("sleep 2; exit 4").is_ok());
        assert!(start(&mut Command::new("/nonexistent")).is_err());
    }

    #[test]
    fn only_the_first_installed_editor_is_opened() {
        let mut tried = Vec::new();
        let attempts = [false, true, true].into_iter().enumerate();
        let result = first_success(attempts.map(|(number, installed)| {
            tried.push(number);
            installed
                .then_some(())
                .ok_or(io::ErrorKind::NotFound.into())
        }));
        assert!(result.is_ok());
        assert_eq!(tried, [0, 1]);
        assert!(first_success(std::iter::empty()).is_err());
    }

    #[test]
    fn files_are_revealed_and_folders_are_opened() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a");
        std::fs::write(&file, "").unwrap();
        assert_eq!(
            OpenWith::Files.destination(&file),
            Destination::Reveal(file.clone())
        );
        assert_eq!(
            OpenWith::Terminal.destination(&file),
            Destination::Terminal(dir.path().into())
        );
        assert_eq!(
            OpenWith::Files.destination(dir.path()),
            Destination::Folder(dir.path().into())
        );
        assert_eq!(OpenWith::Editor.destination(&file), Destination::Text(file));
        assert_eq!(
            OpenWith::Editor.destination(dir.path()),
            Destination::Editor(dir.path().into())
        );
        // フォルダに見せかけたアプリを起動しない。
        for package in ["a.app", "b/Contents"] {
            std::fs::create_dir_all(dir.path().join(package)).unwrap();
        }
        for package in ["a.app", "b"].map(|name| dir.path().join(name)) {
            let destination = OpenWith::Files.destination(&package);
            assert_eq!(destination, Destination::Reveal(package));
        }
    }
}
