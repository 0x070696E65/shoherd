//! 各ツールの CLI に、ブラウザでログインさせる。決まりは specs/Login.tla。ログアウトも CLI にさせる。
//!
//! パスワードはブラウザで入力し、ログインの情報は CLI が自分の保存先に書く。ShoHerd はどちらも読まない。
//! ブラウザに出るコードを求める CLI には、利用者が貼り付けたものを渡す。どこにも残さない。

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use shoherd_adapters::is_signed_in_to_opencode;
use shoherd_core::Harness;

use crate::agent::Tool;
use crate::command::{name_of, prepare, run, variable};
use crate::open::Destination;
use crate::service::{Error, Service, lock};

/// ブラウザでのログインを待つ時間。ページを閉じられても、CLI には伝わらない。
const LIMIT: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_millis(100);
/// ターミナルでのログインが済んだかを、調べる間隔
const LOOK: Duration = Duration::from_secs(1);
/// 止めるよう頼んでから、強制的に終わらせるまでの時間
const GRACE: Duration = Duration::from_secs(1);
/// コードを渡してから、CLI が確かめ終わるのを待つ時間
const CODE_LIMIT: Duration = Duration::from_secs(15);
const LOGOUT_LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoginResult {
    SignedIn,
    Failed,
    TimedOut,
    /// 利用者がやめたか、同じツールで次のログインを始めた
    Cancelled,
}

/// ログインが終わるのを待っている CLI。捨てると止まる。
pub trait LoginRun: Send {
    /// 終わっていれば、成功したか
    fn finished(&mut self) -> Option<bool>;
    /// ブラウザに出たコードを渡す。
    fn enter(&mut self, code: &str);
}

/// 待っているログイン。ツールごとに1つだけ動かす。
#[derive(Default)]
pub(crate) struct Logins(Mutex<Running>);

#[derive(Default)]
struct Running {
    count: u64,
    all: HashMap<Harness, Waiting>,
}

struct Waiting {
    id: u64,
    /// 別のアカウントの場所
    home: Option<PathBuf>,
    run: Box<dyn LoginRun>,
}

impl Running {
    fn get(&mut self, harness: Harness, id: u64) -> Option<&mut Waiting> {
        self.all.get_mut(&harness).filter(|one| one.id == id)
    }
}

impl Logins {
    /// 終わるまで待つ。始められなければ `None`
    fn run(
        &self,
        harness: Harness,
        home: Option<&Path>,
        start: impl FnOnce() -> Option<Box<dyn LoginRun>>,
        limit: Duration,
    ) -> Option<LoginResult> {
        let mine = {
            let mut running = lock(&self.0);
            // 前のものを止め終わってから始める。Codex は待ち受けるポートが決まっていて、2つは動かせない。
            running.all.remove(&harness);
            let run = start()?;
            running.count += 1;
            let id = running.count;
            let home = home.map(Path::to_owned);
            running.all.insert(harness, Waiting { id, home, run });
            id
        };
        let deadline = Instant::now() + limit;
        loop {
            thread::sleep(POLL);
            let running = &mut lock(&self.0);
            let Some(current) = running.get(harness, mine) else {
                return Some(LoginResult::Cancelled);
            };
            let result = match current.run.finished() {
                Some(true) => LoginResult::SignedIn,
                Some(false) => LoginResult::Failed,
                None if Instant::now() >= deadline => LoginResult::TimedOut,
                None => continue,
            };
            running.all.remove(&harness);
            return Some(result);
        }
    }

    /// `home` のために待っている CLI にコードを渡し、終わったかを返す。待っていなければ `None`
    fn enter(
        &self,
        harness: Harness,
        home: Option<&Path>,
        code: &str,
        limit: Duration,
    ) -> Option<bool> {
        let id = {
            let all = &mut lock(&self.0).all;
            let current = all.get_mut(&harness)?;
            // 別のアカウントで始め直していたら、渡さない。
            if current.home.as_deref() != home {
                return None;
            }
            current.run.enter(code);
            current.id
        };
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            thread::sleep(POLL);
            if lock(&self.0).get(harness, id).is_none() {
                return Some(true);
            }
        }
        Some(false)
    }
}

impl Service {
    /// ブラウザでログインが終わるまで待つ。`home` は別のアカウントの場所
    pub fn login(&self, harness: Harness, home: Option<&Path>) -> Result<LoginResult, Error> {
        let tool = self.login_tool(harness, home)?;
        let start = || match harness {
            Harness::OpenCode => self.login_in_terminal(&tool),
            _ => self.ports.agent.login(&tool),
        };
        let result = self.logins.run(harness, home, start, LIMIT);
        result.ok_or(Error::NotFound)
    }

    /// つなぐ会社を選んだり、鍵を貼り付けたりするので、利用者のターミナルで動かす。
    fn login_in_terminal(&self, tool: &Tool) -> Option<Box<dyn LoginRun>> {
        let program = match &tool.command {
            Some(program) => program.to_str()?,
            None => name_of(tool.harness),
        };
        let command = [program, "auth", "login"].map(str::to_owned).into();
        let folder = self.ports.home.clone()?;
        let opened = (self.ports.opener).open(&Destination::Run { folder, command });
        opened.ok()?;
        Some(Box::new(InTerminal {
            data: self.homes().main(tool.harness).to_owned(),
            looked_at: Instant::now(),
        }))
    }

    /// 同じアカウントを使っている、ターミナルやほかのアプリもログアウトする。できたかを返す。
    pub fn logout(&self, harness: Harness, home: Option<&Path>) -> Result<bool, Error> {
        let tool = self.login_tool(harness, home)?;
        Ok(self.ports.agent.logout(&tool))
    }

    fn login_tool(&self, harness: Harness, home: Option<&Path>) -> Result<Tool, Error> {
        self.refuse_if_read_only()?;
        let tool = self.account(harness, home).ok_or(Error::NotFound)?;
        // 外したディスクの中などに、フォルダを作り直させない。
        let given = tool.home.as_ref().filter(|_| variable(harness).is_some());
        if given.is_some_and(|home| !home.is_dir()) {
            return Err(Error::NotFound);
        }
        Ok(tool)
    }

    /// ブラウザに出たコードを渡す。CLI が受け付けずに待ち続けていれば `false`
    pub fn enter_login_code(
        &self,
        harness: Harness,
        home: Option<&Path>,
        code: &str,
    ) -> Result<bool, Error> {
        // 折り返して写したときの改行などを除く。途中で改行すると、そこまでで送られてしまう。
        let is_part = |one: &char| !one.is_whitespace() && !one.is_control();
        let code: String = code.chars().filter(is_part).collect();
        let entered = self.logins.enter(harness, home, &code, CODE_LIMIT);
        entered.ok_or(Error::NotFound)
    }

    pub fn cancel_login(&self, harness: Harness) {
        lock(&self.logins.0).all.remove(&harness);
    }

    /// アプリを終えるときに、待っている CLI を残さない。
    pub fn cancel_all_logins(&self) {
        lock(&self.logins.0).all.clear();
    }
}

/// CLI のログインを始める。ブラウザは CLI が開き、結果も自分で受け取る。
pub(crate) fn start(tool: &Tool) -> Option<Box<dyn LoginRun>> {
    let mut command = prepare(tool)?;
    command.args(match tool.harness {
        Harness::ClaudeCode => &["auth", "login"][..],
        Harness::Codex | Harness::Agy => &["login"],
        Harness::Grok => &["login", "--oauth"],
        // ターミナルで動かす（`login_in_terminal`）。
        Harness::OpenCode => return None,
    });
    Some(Box::new(Cli::start(command)?))
}

/// CLI にログアウトさせる。どの CLI も、確認を求めずに終わる。
pub(crate) fn end(tool: &Tool) -> bool {
    let Some(mut command) = prepare(tool) else {
        return false;
    };
    command.args(match tool.harness {
        Harness::ClaudeCode => &["auth", "logout"][..],
        Harness::Codex | Harness::Agy | Harness::Grok => &["logout"],
        Harness::OpenCode => return false,
    });
    run(command, "", LOGOUT_LIMIT).is_ok()
}

/// ターミナルで進めているログイン。やめても、ターミナルは利用者のものなので閉じない。
struct InTerminal {
    /// OpenCode のデータのフォルダ
    data: PathBuf,
    looked_at: Instant,
}

impl LoginRun for InTerminal {
    fn finished(&mut self) -> Option<bool> {
        if self.looked_at.elapsed() < LOOK {
            return None;
        }
        self.looked_at = Instant::now();
        is_signed_in_to_opencode(&self.data).filter(|is_signed_in| *is_signed_in)
    }

    fn enter(&mut self, _: &str) {}
}

struct Cli {
    child: Child,
    /// CLI の入力につながる端末
    input: File,
}

impl Cli {
    fn start(mut command: Command) -> Option<Self> {
        let (input, terminal) = open_terminal().ok()?;
        // npm で入れた CLI は別のプロセスを動かすので、まとめて止められるようにする。
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command
            .stdin(terminal)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        Some(Self { child, input })
    }

    fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    #[cfg(unix)]
    fn stop(&self, force: bool) {
        use rustix::process::{Pid, Signal, kill_process_group};
        let signal = if force { Signal::KILL } else { Signal::TERM };
        let _ = kill_process_group(Pid::from_child(&self.child), signal);
    }

    #[cfg(not(unix))]
    fn stop(&mut self, _: bool) {
        let _ = self.child.kill();
    }
}

impl LoginRun for Cli {
    fn finished(&mut self) -> Option<bool> {
        match self.child.try_wait() {
            Ok(status) => status.map(|status| status.success()),
            Err(_) => Some(false),
        }
    }

    fn enter(&mut self, code: &str) {
        let Ok(mut input) = self.input.try_clone() else {
            return;
        };
        let line = format!("{code}\n");
        // CLI が読まないと、長いコードは書き終わらない。渡せたかは、CLI が終わるかで分かる。
        thread::spawn(move || input.write_all(line.as_bytes()));
    }
}

/// CLI の入力にする端末と、そこへ書く口。Grok は、端末につながないとコードを受け取らない。
#[cfg(unix)]
fn open_terminal() -> io::Result<(File, Stdio)> {
    use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};

    let (input, terminal) = shoherd_adapters::open_terminal()?;
    let mut mode = tcgetattr(&terminal)?;
    // 行ごとに受け取る設定では、1024 文字までしか渡せない。
    mode.local_modes -= LocalModes::ICANON | LocalModes::ECHO;
    tcsetattr(&terminal, OptionalActions::Now, &mode)?;
    Ok((input, terminal.into()))
}

#[cfg(not(unix))]
fn open_terminal() -> io::Result<(File, Stdio)> {
    Err(io::ErrorKind::Unsupported.into())
}

impl Drop for Cli {
    fn drop(&mut self) {
        // 終わった後の番号は、別のプロセスが使っているかもしれない。
        if self.has_ended() {
            return;
        }
        self.stop(false);
        let deadline = Instant::now() + GRACE;
        while Instant::now() < deadline {
            if self.has_ended() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.stop(true);
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    /// 動いている数を数え、`result` に書かれた結果で終わる。
    #[derive(Default)]
    struct State {
        alive: usize,
        most: usize,
        result: Option<bool>,
        codes: Vec<String>,
    }

    struct Fake(Arc<Mutex<State>>);

    impl Fake {
        fn start(state: &Arc<Mutex<State>>) -> Option<Box<dyn LoginRun>> {
            let mut now = lock(state);
            now.alive += 1;
            now.most = now.most.max(now.alive);
            Some(Box::new(Self(state.clone())))
        }
    }

    impl LoginRun for Fake {
        fn finished(&mut self) -> Option<bool> {
            lock(&self.0).result
        }

        /// 「good」なら終わる。
        fn enter(&mut self, code: &str) {
            let mut state = lock(&self.0);
            state.codes.push(code.into());
            state.result = (code == "good").then_some(true);
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            lock(&self.0).alive -= 1;
        }
    }

    fn wait_until(mut is_done: impl FnMut() -> bool) {
        let deadline = Instant::now() + LONG;
        while !is_done() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_result_is_told_and_nothing_is_left() {
        let logins = Logins::default();
        let state = Arc::<Mutex<State>>::default();
        for (result, limit, told) in [
            (Some(true), LONG, LoginResult::SignedIn),
            (Some(false), LONG, LoginResult::Failed),
            (None, Duration::ZERO, LoginResult::TimedOut),
            // 時間切れと同時に終わっていたら、終わったほうを信じる。
            (Some(true), Duration::ZERO, LoginResult::SignedIn),
        ] {
            lock(&state).result = result;
            let start = || Fake::start(&state);
            let result = logins.run(Harness::Codex, None, start, limit);
            assert_eq!(result, Some(told));
            assert_eq!(lock(&state).alive, 0);
        }
    }

    #[test]
    fn a_new_login_replaces_only_the_one_of_the_same_tool() {
        let logins = &Logins::default();
        let [codex, claude] = &[(); 2].map(|()| Arc::<Mutex<State>>::default());
        let count = || lock(&logins.0).count;
        let alive = |state: &Mutex<State>| lock(state).alive;
        thread::scope(|scope| {
            let run = |harness, state| {
                scope.spawn(move || logins.run(harness, None, || Fake::start(state), LONG))
            };
            let other = run(Harness::ClaudeCode, claude);
            let first = run(Harness::Codex, codex);
            wait_until(|| count() == 2);
            let second = run(Harness::Codex, codex);
            assert_eq!(first.join().unwrap(), Some(LoginResult::Cancelled));
            assert_eq!(alive(codex), 1);
            lock(codex).result = Some(true);
            assert_eq!(second.join().unwrap(), Some(LoginResult::SignedIn));

            // 始められなくても、前のものは残さない。
            lock(&logins.0).all.clear();
            assert_eq!(other.join().unwrap(), Some(LoginResult::Cancelled));
            assert_eq!(logins.run(Harness::Agy, None, || None, LONG), None);
            assert_eq!([alive(codex), alive(claude)], [0, 0]);
            assert_eq!(lock(codex).most, 1);
        });
    }

    #[test]
    fn a_code_is_given_only_to_the_login_of_the_same_account() {
        let logins = &Logins::default();
        let state = &Arc::<Mutex<State>>::default();
        let home = Path::new("/work");
        let enter = |home, code| logins.enter(Harness::Grok, home, code, Duration::ZERO);
        assert_eq!(enter(Some(home), "good"), None);
        thread::scope(|scope| {
            let start = || Fake::start(state);
            let login = scope.spawn(move || logins.run(Harness::Grok, Some(home), start, LONG));
            wait_until(|| lock(state).alive == 1 && lock(&logins.0).all.len() == 1);
            assert_eq!(enter(None, "good"), None);
            // 受け付けられなくても、やり直せる。
            assert_eq!(enter(Some(home), "bad"), Some(false));
            let good = logins.enter(Harness::Grok, Some(home), "good", LONG);
            assert_eq!(good, Some(true));
            assert_eq!(login.join().unwrap(), Some(LoginResult::SignedIn));
        });
        assert_eq!(lock(state).codes, ["bad", "good"]);
    }

    fn shell(script: &str) -> Cli {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        Cli::start(command).unwrap()
    }

    #[test]
    fn the_exit_code_tells_whether_it_succeeded() {
        for (script, result) in [("exit 0", true), ("exit 3", false)] {
            let mut cli = shell(script);
            wait_until(|| cli.finished().is_some());
            assert_eq!(cli.finished(), Some(result));
        }
        // 入力は開いたままにする。
        let mut waiting = shell("read -r line");
        thread::sleep(Duration::from_millis(300));
        assert_eq!(waiting.finished(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_long_code_reaches_a_command_that_reads_from_a_terminal() {
        let code = "a1-_#".repeat(1000);
        let script = r#"[ -t 0 ] && read -r line && [ "${#line}" = 5000 ]"#;
        let mut cli = shell(script);
        cli.enter(&code);
        wait_until(|| cli.finished().is_some());
        assert_eq!(cli.finished(), Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn logging_out_is_left_to_the_command_of_the_tool() {
        use std::fs::{Permissions, set_permissions, write};
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let command = dir.path().join("tool");
        // 引数と、データの場所を見る。
        let script =
            "#!/bin/sh\n[ \"$*:$CLAUDE_CONFIG_DIR$CODEX_HOME\" = \"$(cat \"$0.want\")\" ]\n";
        write(&command, script).unwrap();
        set_permissions(&command, Permissions::from_mode(0o755)).unwrap();
        let home = dir.path().to_str().unwrap();
        for (harness, want) in [
            (Harness::ClaudeCode, format!("auth logout:{home}")),
            (Harness::Codex, format!("logout:{home}")),
            (Harness::Agy, "logout:".into()),
        ] {
            let tool = Tool {
                harness,
                command: Some(command.clone()),
                home: Some(home.into()),
            };
            write(dir.path().join("tool.want"), &want).unwrap();
            assert!(end(&tool), "{want}");
            write(dir.path().join("tool.want"), "").unwrap();
            assert!(!end(&tool));
        }
    }

    #[cfg(unix)]
    #[test]
    fn everything_the_command_started_is_stopped() {
        use rustix::process::{Pid, test_kill_process};
        let dir = tempfile::tempdir().unwrap();
        for ignoring in ["", "trap '' TERM;"] {
            let file = dir.path().join("pid");
            let script = format!(
                "{ignoring} sleep 60 & echo $! > '{0}.part'; mv '{0}.part' '{0}'; wait",
                file.display()
            );
            let cli = shell(&script);
            wait_until(|| file.exists());
            let text = std::fs::read_to_string(&file).unwrap();
            let child = Pid::from_raw(text.trim().parse().unwrap()).unwrap();
            assert!(test_kill_process(child).is_ok());
            drop(cli);
            wait_until(|| test_kill_process(child).is_err());
            std::fs::remove_file(&file).unwrap();
        }
    }
}
