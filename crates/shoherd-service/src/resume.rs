//! 終わった CLI のセッションを、ターミナルで続きから開く。

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use shoherd_adapters::ProcessTable;
use shoherd_core::{Harness, Origin, ProcessState, Session};

use crate::codex_cli::is_cli;
use crate::command::{name_of, variable};

/// 開いた CLI が、監視で見つかるようになるまでの時間
const STARTUP: Duration = Duration::from_secs(10);

/// 続けて押しても同じ会話を二重に開かないよう、開いた時刻を覚える。
#[derive(Debug, Default)]
pub struct Resumed(HashMap<String, Instant>);

impl Resumed {
    /// 開いてよければ `true` を返し、開いたことにする。
    pub fn begin(&mut self, id: &str, now: Instant) -> bool {
        self.0.retain(|_, at| now.duration_since(*at) < STARTUP);
        let is_new = !self.0.contains_key(id);
        if is_new {
            self.0.insert(id.to_owned(), now);
        }
        is_new
    }

    pub fn cancel(&mut self, id: &str) {
        self.0.remove(id);
    }
}

/// 続きから開くコマンド。CLI のセッションでないか、まだどこかで動いているかもしれなければ `None`
///
/// 指示は送らないので、開いただけでは処理は始まらない。`program` は利用者が指定したコマンド、
/// `data` はふだんと違う場所にあるログの場所。
pub fn command(
    session: &Session,
    table: &ProcessTable,
    program: Option<&Path>,
    data: Option<&Path>,
) -> Option<Vec<String>> {
    let is_cli = matches!(
        session.origin,
        Origin::ClaudeCli
            | Origin::CodexCli
            | Origin::AgyCli
            | Origin::GrokCli
            | Origin::OpenCodeCli
            | Origin::Herdr
    );
    let id = &session.session_id;
    if !is_cli || !is_plain(id) || !has_ended(session, table) {
        return None;
    }
    let flag = match session.harness {
        Harness::ClaudeCode | Harness::Grok => "--resume",
        Harness::Codex => "resume",
        Harness::Agy => "--conversation",
        Harness::OpenCode => "--session",
    };
    let mut command = Vec::new();
    // ふだんと違う場所のログは、CLI にも場所を伝えないと見つからない。
    if let (Some(name), Some(data)) = (variable(session.harness), data) {
        command.extend(["env".into(), format!("{name}={}", data.to_str()?)]);
    }
    let program = match program {
        Some(program) => program.to_str()?,
        None => name_of(session.harness),
    };
    command.extend([program, flag, id].map(str::to_owned));
    Some(command)
}

/// ログから読んだ ID が、コマンドの別の引数に化けないか。
fn is_plain(id: &str) -> bool {
    id.starts_with(|first: char| first.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

fn has_ended(session: &Session, table: &ProcessTable) -> bool {
    match session.process.state {
        ProcessState::Ended => true,
        // 画面を閉じても、サーバーは残る。動いている会話を2つの画面で開いても、同じものが見えるだけ。
        _ if session.harness == Harness::OpenCode => true,
        ProcessState::Shared if session.harness == Harness::Codex => true,
        // Codex のサーバーが会話を閉じた後は、CLI が終わっていても「不明」になる。
        ProcessState::Unknown if session.harness == Harness::Codex => !table
            .iter()
            .any(|process| is_cli(process) && process.started_at <= session.last_io),
        _ => false,
    }
}

/// 利用者のシェルに渡す1行。終わった後もターミナルを閉じず、同じフォルダで使えるようにする。
pub fn shell_line(command: &[String]) -> String {
    let words: Vec<_> = command.iter().map(|word| quoted(word)).collect();
    format!("{}; exec $SHELL -l", words.join(" "))
}

/// 1度だけ動く、macOS のターミナルに渡すスクリプト。`PATH` を設定に合わせるため、利用者のシェルで動かす。
/// `command` が空なら、そのフォルダでシェルを開くだけにする。
#[cfg(any(target_os = "macos", test))]
fn script(folder: &str, command: &[String]) -> String {
    let run = if command.is_empty() {
        String::new()
    } else {
        format!(" -i -c {}", quoted(&shell_line(command)))
    };
    format!(
        "#!/bin/sh\nrm -f -- \"$0\"\ncd -- {} || exit\nexec \"$SHELL\" -l{run}\n",
        quoted(folder)
    )
}

/// スクリプトを書き、`open` に渡す。ターミナルを直接操作すると、macOS の許可が要る。
#[cfg(target_os = "macos")]
pub fn with_script(
    folder: &Path,
    command: &[String],
    open: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::{self, Write};
    use std::os::unix::fs::OpenOptionsExt;

    let folder = folder.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    let name = format!("{}.command", crate::agent::temporary_name());
    let path = std::env::temp_dir().join(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&path)?;
    let written = file.write_all(script(folder, command).as_bytes());
    drop(file);
    let result = written.and_then(|()| open(&path));
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    result
}

/// シェルが何も読み替えない形にする。
pub fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn the_script_runs_the_command_as_is_in_the_folder_and_removes_itself() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let folder = root.join("it's $HOME `x`");
        fs::create_dir(&folder).unwrap();
        let path = root.join("a.command");
        let odd = "a'b \"$HOME\" $(x) \\ ;";
        let show = "printf '<%s>' \"$PWD\" \"$@\"";
        let command = ["sh", "-c", show, "sh", odd].map(str::to_owned);
        fs::write(&path, script(folder.to_str().unwrap(), &command)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();

        let output = Command::new("/bin/sh")
            .arg(&path)
            .env("SHELL", "/bin/sh")
            .env("HOME", &root)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            output.contains(&format!("<{}><{odd}>", folder.display())),
            "{output}"
        );
        assert!(!path.exists());
    }

    #[test]
    fn without_a_command_the_script_opens_a_shell_in_the_folder() {
        assert_eq!(
            script("/a b", &[]),
            "#!/bin/sh\nrm -f -- \"$0\"\ncd -- '/a b' || exit\nexec \"$SHELL\" -l\n"
        );
    }

    #[test]
    fn an_id_cannot_become_another_argument() {
        assert!(is_plain("00000000-0000-7000-8000-000000000001"));
        for id in ["", "--last", "a b", "a;b", "$(a)", "a\nb"] {
            assert!(!is_plain(id), "{id}");
        }
    }

    #[test]
    fn a_session_is_opened_once_until_its_process_can_be_seen() {
        let (mut resumed, now) = (Resumed::default(), Instant::now());
        assert!(resumed.begin("a", now));
        assert!(!resumed.begin("a", now + STARTUP / 2));
        assert!(resumed.begin("b", now + STARTUP / 2));
        assert!(resumed.begin("a", now + STARTUP));
        resumed.cancel("a");
        assert!(resumed.begin("a", now + STARTUP));
    }
}
