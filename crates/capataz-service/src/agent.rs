//! Claude Code と Codex の CLI に、決まった形の答えを1回だけ頼む。
//!
//! ツールには何の操作も許さず、会話の履歴も残させない。

use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use capataz_core::Harness;
use serde_json::Value;

const LIMIT: Duration = Duration::from_secs(180);
const SHELL_LIMIT: Duration = Duration::from_secs(10);
/// シェルの起動時に出る文と、`PATH` を見分ける印
const MARK: &str = "__CAPATAZ_PATH__";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskError {
    Timeout,
    Failed,
}

/// AI に頼む処理。テストでは決まった答えを返すものに差し替える。
pub trait Agent: Send + Sync {
    fn is_available(&self, harness: Harness) -> bool;
    /// `schema` に合う JSON を返す。
    fn ask(&self, harness: Harness, prompt: &str, schema: &Value) -> Result<Value, AskError>;
}

pub struct SystemAgent;

impl Agent for SystemAgent {
    fn is_available(&self, harness: Harness) -> bool {
        program(harness).is_some()
    }

    fn ask(&self, harness: Harness, prompt: &str, schema: &Value) -> Result<Value, AskError> {
        let program = program(harness).ok_or(AskError::Failed)?;
        let folder = Folder::new().map_err(|_| AskError::Failed)?;
        let mut command = Command::new(program);
        // 作業中のプロジェクトの指示や設定を読ませないため、空のフォルダで動かす。
        command.current_dir(&folder.0).env("PATH", search_path());
        for (name, _) in env::vars_os() {
            // Claude Code の中から Capataz を起動していると、入れ子とみなされて動かない。
            if name.to_string_lossy().starts_with("CLAUDECODE") {
                command.env_remove(name);
            }
        }
        match harness {
            Harness::ClaudeCode => {
                command
                    .args(["--print", "--output-format", "json", "--json-schema"])
                    .arg(schema.to_string())
                    .args(["--tools", "", "--no-session-persistence"])
                    .args(["--setting-sources", "", "--strict-mcp-config"])
                    .args(["--disable-slash-commands", "--model", "sonnet"])
                    .args(["--effort", "low"]);
                let output = run(command, prompt, LIMIT)?;
                let mut answer: Value =
                    serde_json::from_slice(&output).map_err(|_| AskError::Failed)?;
                Ok(answer["structured_output"].take())
            }
            Harness::Codex => {
                let (form, answer) = (folder.0.join("schema.json"), folder.0.join("answer.json"));
                fs::write(&form, schema.to_string()).map_err(|_| AskError::Failed)?;
                command
                    .args([
                        "exec",
                        "--ephemeral",
                        "--ignore-user-config",
                        "--ignore-rules",
                    ])
                    .args(["--skip-git-repo-check", "--sandbox", "read-only"])
                    .args(["--color", "never", "--output-schema"])
                    .arg(form)
                    .arg("--output-last-message")
                    .arg(&answer)
                    .arg("-");
                run(command, prompt, LIMIT)?;
                let answer = fs::read(answer).map_err(|_| AskError::Failed)?;
                serde_json::from_slice(&answer).map_err(|_| AskError::Failed)
            }
            Harness::Agy | Harness::Grok => Err(AskError::Failed),
        }
    }
}

/// 使い終わったら消える、自分だけの一時フォルダ。
struct Folder(PathBuf);

impl Folder {
    fn new() -> io::Result<Self> {
        let path = env::temp_dir().join(temporary_name());
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // 中には自分で作った2つのファイルしかない。
        for name in ["schema.json", "answer.json"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

/// ほかと重ならない、一時ファイルの名前。
pub fn temporary_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| now.as_nanos());
    // 効果音とアイコンを同時に頼むと、時刻だけでは名前が重なることがある。
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("capataz-{}-{nanos}-{count}", std::process::id())
}

fn program(harness: Harness) -> Option<PathBuf> {
    let name = match harness {
        Harness::ClaudeCode => "claude",
        Harness::Codex => "codex",
        Harness::Agy | Harness::Grok => return None,
    };
    env::split_paths(search_path())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// 利用者のシェルの `PATH`。アプリとして起動すると、環境変数には最小限のものしかない。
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
        let usual = [".local/bin", ".local/share/mise/shims"].map(|dir| home.join(dir));
        let usual = usual.iter().filter_map(|dir| dir.to_str());
        let system = ["/opt/homebrew/bin", "/usr/local/bin"];
        let all = found.into_iter().chain([own.as_str()]);
        all.chain(usual).chain(system).collect::<Vec<_>>().join(":")
    })
}

/// 標準入力を渡して終わるまで待ち、標準出力を返す。`limit` を過ぎたら終わらせる。
fn run(mut command: Command, input: &str, limit: Duration) -> Result<Vec<u8>, AskError> {
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = Running(child.map_err(|_| AskError::Failed)?);
    if let Some(mut stdin) = child.0.stdin.take() {
        // 読まずに終わるコマンドもある。失敗したかは終了コードで分かる。
        let _ = stdin.write_all(input.as_bytes());
    }
    let mut stdout = child.0.stdout.take().ok_or(AskError::Failed)?;
    let reading = thread::spawn(move || {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output).map(|_| output)
    });
    let deadline = Instant::now() + limit;
    loop {
        match child.0.try_wait().map_err(|_| AskError::Failed)? {
            Some(status) if status.success() => break,
            Some(_) => return Err(AskError::Failed),
            None if Instant::now() >= deadline => return Err(AskError::Timeout),
            None => thread::sleep(Duration::from_millis(50)),
        }
    }
    let output = reading.join().map_err(|_| AskError::Failed)?;
    output.map_err(|_| AskError::Failed)
}

/// 途中でやめたときに、自分が起動したコマンドを残さない。
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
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
        assert_eq!(run(Command::new("/none"), "", limit), Err(AskError::Failed));
    }

    #[test]
    fn a_command_that_never_ends_is_stopped() {
        let started = Instant::now();
        let result = run(shell("exec sleep 30"), "", Duration::from_millis(200));
        assert_eq!(result, Err(AskError::Timeout));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn working_folders_made_at_the_same_time_are_separate() {
        let make = || thread::spawn(|| (0..50).map(|_| Folder::new().unwrap()).collect::<Vec<_>>());
        let made = [make(), make(), make()].map(|one| one.join().unwrap());
        assert!(made.iter().flatten().all(|folder| folder.0.is_dir()));
    }

    #[test]
    fn the_working_folder_is_removed_after_use() {
        let folder = Folder::new().unwrap();
        let path = folder.0.clone();
        fs::write(path.join("schema.json"), "{}").unwrap();
        drop(folder);
        assert!(!path.exists());
    }
}
