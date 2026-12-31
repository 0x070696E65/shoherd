//! 各ツールの CLI を探して動かす。

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use shoherd_core::Harness;

use crate::agent::{AskError, Tool};

const SHELL_LIMIT: Duration = Duration::from_secs(10);
/// シェルの起動時に出る文と、`PATH` を見分ける印
const MARK: &str = "__SHOHERD_PATH__";

/// `tool` を動かす準備。見つからなければ `None`
pub fn prepare(tool: &Tool) -> Option<Command> {
    Some(with_environment(Command::new(program_of(tool)?), tool))
}

/// `script` をシェルで動かす準備。その中では、`tool` を名前だけで呼べる。
pub fn shell(tool: &Tool, script: &str) -> Option<Command> {
    program_of(tool)?;
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]);
    Some(with_environment(command, tool))
}

fn program_of(tool: &Tool) -> Option<PathBuf> {
    match &tool.command {
        Some(path) => Some(path.clone()).filter(|path| path.is_file()),
        None => find(tool.harness),
    }
}

fn with_environment(mut command: Command, tool: &Tool) -> Command {
    command.env("PATH", search_path());
    for (name, _) in env::vars_os() {
        let text = name.to_string_lossy();
        // Claude Code の中から ShoHerd を起動していると、入れ子とみなされて動かない。
        // 考える深さは、環境変数のほうが引数より優先される。
        if text.starts_with("CLAUDECODE") || text == "CLAUDE_CODE_EFFORT_LEVEL" {
            command.env_remove(name);
        }
    }
    if let Some(variable) = variable(tool.harness) {
        match &tool.home {
            Some(home) => command.env(variable, home),
            // ふだんの場所でも、渡すとログインの情報を別の場所に探しに行く。
            None => command.env_remove(variable),
        };
    }
    command
}

/// データの場所を伝える環境変数。agy と OpenCode にはない。
pub fn variable(harness: Harness) -> Option<&'static str> {
    match harness {
        Harness::ClaudeCode => Some("CLAUDE_CONFIG_DIR"),
        Harness::Codex => Some("CODEX_HOME"),
        Harness::Grok => Some("GROK_HOME"),
        // データだけを分けることはできない。
        Harness::Agy | Harness::OpenCode => None,
    }
}

pub fn name_of(harness: Harness) -> &'static str {
    match harness {
        Harness::ClaudeCode => "claude",
        Harness::Codex => "codex",
        Harness::Agy => "agy",
        Harness::Grok => "grok",
        Harness::OpenCode => "opencode",
    }
}

/// エージェントを動かすプロセスの名前か。配布されている Grok の名前には、OS の名前が付く。
pub fn is_agent(process: &str) -> bool {
    let names = ["claude", "codex", "agy", "grok", "opencode"];
    names.contains(&process) || process.starts_with("grok-")
}

/// 設定で決めていないときに使うコマンド。
pub fn find(harness: Harness) -> Option<PathBuf> {
    which(name_of(harness))
}

/// 利用者がターミナルで使えるコマンド。
pub fn which(name: &str) -> Option<PathBuf> {
    env::split_paths(search_path())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// 利用者のシェルの `PATH`。アプリとして起動すると、環境変数には最小限のものしかない。
///
/// プロジェクトの中でも動かすので、そこにある同じ名前のものを指しうる、相対の場所は除く。
fn search_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let own = env::var("PATH").unwrap_or_default();
        let shell = env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
        let mut command = Command::new(shell);
        command.args([
            "-l",
            "-i",
            "-c",
            &format!("printf '\\n{MARK}%s\\n' \"$PATH\""),
        ]);
        let output = run(command, "", SHELL_LIMIT).unwrap_or_default();
        let output = String::from_utf8_lossy(&output);
        let found = output.lines().find_map(|line| line.strip_prefix(MARK));
        let home = env::home_dir().unwrap_or_default();
        let usual =
            [".local/bin", ".local/share/mise/shims", ".opencode/bin"].map(|dir| home.join(dir));
        let usual = usual.iter().filter_map(|dir| dir.to_str());
        let system = ["/opt/homebrew/bin", "/usr/local/bin"];
        let all = found.into_iter().chain([own.as_str()]);
        let all: Vec<_> = all.chain(usual).chain(system).collect();
        only_absolute(&all.join(":"))
    })
}

fn only_absolute(path: &str) -> String {
    let dirs = path.split(':').filter(|dir| dir.starts_with('/'));
    dirs.collect::<Vec<_>>().join(":")
}

/// 標準入力を渡して終わるまで待ち、標準出力を返す。失敗で終わったらエラーにする。
pub fn run(command: Command, input: &str, limit: Duration) -> Result<Vec<u8>, AskError> {
    match finish(command, input, limit)? {
        (true, output) => Ok(output),
        (false, _) => Err(AskError::Failed),
    }
}

/// 終わるまで待ち、成功したかと標準出力を返す。`limit` を過ぎたら終わらせる。
pub fn finish(command: Command, input: &str, limit: Duration) -> Result<(bool, Vec<u8>), AskError> {
    let mut child = Running::start(command)?;
    if let Some(mut stdin) = child.0.stdin.take() {
        // 読まずに終わるコマンドもある。失敗したかは終了コードで分かる。
        let _ = stdin.write_all(input.as_bytes());
    }
    let mut stdout = child.0.stdout.take().ok_or(AskError::Failed)?;
    let reading = thread::spawn(move || {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output).map(|_| output)
    });
    let success = child.wait(Instant::now() + limit)?;
    let output = reading.join().map_err(|_| AskError::Failed)?;
    Ok((success, output.map_err(|_| AskError::Failed)?))
}

/// 途中でやめたときに、自分が起動したコマンドを残さない。
pub struct Running(pub Child);

impl Running {
    pub fn start(mut command: Command) -> Result<Self, AskError> {
        let child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        child.map(Self).map_err(|_| AskError::Failed)
    }

    /// 終わるのを待ち、成功したかを返す。
    pub fn wait(&mut self, deadline: Instant) -> Result<bool, AskError> {
        loop {
            match self.0.try_wait().map_err(|_| AskError::Failed)? {
                Some(status) => return Ok(status.success()),
                None if Instant::now() >= deadline => return Err(AskError::Timeout),
                None => thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `path` がふだんの場所なら `None`
pub fn unusual(harness: Harness, path: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let usual = match harness {
        Harness::ClaudeCode => ".claude",
        Harness::Codex => ".codex",
        Harness::Agy => ".gemini",
        Harness::Grok => ".grok",
        Harness::OpenCode => ".local/share/opencode",
    };
    let is_usual = home.is_some_and(|home| home.join(usual) == path);
    (!is_usual).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn input_is_passed_and_output_is_returned() {
        let limit = Duration::from_secs(5);
        assert_eq!(
            run(shell("cat"), "こんにちは", limit),
            Ok("こんにちは".into())
        );
        assert_eq!(run(shell("exit 3"), "x", limit), Err(AskError::Failed));
        assert_eq!(
            finish(shell("echo no; exit 1"), "", limit),
            Ok((false, b"no\n".to_vec()))
        );
        assert_eq!(run(Command::new("/none"), "", limit), Err(AskError::Failed));
    }

    #[test]
    fn places_that_depend_on_the_current_folder_are_not_searched() {
        let path = "/usr/bin:.::node_modules/.bin:~/bin:/bin:";
        assert_eq!(only_absolute(path), "/usr/bin:/bin");
    }

    #[test]
    fn a_command_that_never_ends_is_stopped() {
        let started = Instant::now();
        let result = run(shell("exec sleep 30"), "", Duration::from_millis(200));
        assert_eq!(result, Err(AskError::Timeout));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_folder_is_passed_only_when_it_is_not_the_usual_one() {
        let home = Path::new("/home/me");
        let of = |path: &str| unusual(Harness::ClaudeCode, Path::new(path), Some(home));
        assert_eq!(of("/home/me/.claude"), None);
        assert_eq!(
            of("/home/me/.claude-work"),
            Some("/home/me/.claude-work".into())
        );

        let tool = |home: Option<&str>| Tool {
            harness: Harness::Codex,
            command: Some("/bin/sh".into()),
            home: home.map(PathBuf::from),
        };
        let folder = |tool: &Tool| {
            let command = prepare(tool).unwrap();
            let mut all = command.get_envs();
            let found = all.find(|(name, _)| *name == "CODEX_HOME");
            found.unwrap().1.map(PathBuf::from)
        };
        assert_eq!(
            folder(&tool(Some("/data/codex"))),
            Some("/data/codex".into())
        );
        assert_eq!(folder(&tool(None)), None);
    }

    #[test]
    fn a_chosen_command_that_is_gone_is_not_replaced_by_another() {
        let tool = Tool {
            harness: Harness::Codex,
            command: Some("/none/codex".into()),
            home: None,
        };
        assert!(prepare(&tool).is_none());
    }
}
