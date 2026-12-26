//! 各ツールの CLI に、ブラウザでログインさせる。決まりは specs/Login.tla
//!
//! パスワードはブラウザで入力し、ログインの情報は CLI が自分の保存先に書く。Capataz はどちらも読まない。

use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use capataz_core::Harness;
use serde::Serialize;

use crate::agent::Tool;
use crate::command::prepare;
use crate::service::{Error, Service, lock};

/// ブラウザでのログインを待つ時間。ページを閉じられても、CLI には伝わらない。
const LIMIT: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_millis(100);
/// 止めるよう頼んでから、強制的に終わらせるまでの時間
const GRACE: Duration = Duration::from_secs(1);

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
}

/// 待っているログイン。ツールごとに1つだけ動かす。
#[derive(Default)]
pub(crate) struct Logins(Mutex<Running>);

#[derive(Default)]
struct Running {
    count: u64,
    all: HashMap<Harness, (u64, Box<dyn LoginRun>)>,
}

impl Logins {
    /// 終わるまで待つ。始められなければ `None`
    fn run(
        &self,
        harness: Harness,
        start: impl FnOnce() -> Option<Box<dyn LoginRun>>,
        limit: Duration,
    ) -> Option<LoginResult> {
        let mine = {
            let mut running = lock(&self.0);
            // 前のものを止め終わってから始める。Codex は待ち受けるポートが決まっていて、2つは動かせない。
            running.all.remove(&harness);
            let started = start()?;
            running.count += 1;
            let mine = running.count;
            running.all.insert(harness, (mine, started));
            mine
        };
        let deadline = Instant::now() + limit;
        loop {
            thread::sleep(POLL);
            let all = &mut lock(&self.0).all;
            let current = all.get_mut(&harness).filter(|(id, _)| *id == mine);
            let Some((_, run)) = current else {
                return Some(LoginResult::Cancelled);
            };
            let result = match run.finished() {
                Some(true) => LoginResult::SignedIn,
                Some(false) => LoginResult::Failed,
                None if Instant::now() >= deadline => LoginResult::TimedOut,
                None => continue,
            };
            all.remove(&harness);
            return Some(result);
        }
    }
}

impl Service {
    /// ブラウザでログインが終わるまで待つ。`home` は別のアカウントの場所
    pub fn login(&self, harness: Harness, home: Option<&Path>) -> Result<LoginResult, Error> {
        self.refuse_if_read_only()?;
        let tool = self.account(harness, home).ok_or(Error::NotFound)?;
        // 外したディスクの中などに、フォルダを作り直させない。
        if tool.home.as_ref().is_some_and(|home| !home.is_dir()) {
            return Err(Error::NotFound);
        }
        let start = || self.ports.agent.login(&tool);
        let result = self.logins.run(harness, start, LIMIT);
        result.ok_or(Error::NotFound)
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
    });
    Some(Box::new(Cli::start(command)?))
}

struct Cli(Child);

impl Cli {
    fn start(mut command: Command) -> Option<Self> {
        // npm で入れた CLI は別のプロセスを動かすので、まとめて止められるようにする。
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command
            // コードの貼り付けも受け付ける CLI は、入力が閉じるとやめてしまう。
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
            .map(Self)
    }

    fn has_ended(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }

    #[cfg(unix)]
    fn stop(&self, force: bool) {
        use rustix::process::{Pid, Signal, kill_process_group};
        let signal = if force { Signal::KILL } else { Signal::TERM };
        let _ = kill_process_group(Pid::from_child(&self.0), signal);
    }

    #[cfg(not(unix))]
    fn stop(&mut self, _: bool) {
        let _ = self.0.kill();
    }
}

impl LoginRun for Cli {
    fn finished(&mut self) -> Option<bool> {
        match self.0.try_wait() {
            Ok(status) => status.map(|status| status.success()),
            Err(_) => Some(false),
        }
    }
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
        let _ = self.0.wait();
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
            assert_eq!(logins.run(Harness::Codex, start, limit), Some(told));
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
                scope.spawn(move || logins.run(harness, || Fake::start(state), LONG))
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
            assert_eq!(logins.run(Harness::Agy, || None, LONG), None);
            assert_eq!([alive(codex), alive(claude)], [0, 0]);
            assert_eq!(lock(codex).most, 1);
        });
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
