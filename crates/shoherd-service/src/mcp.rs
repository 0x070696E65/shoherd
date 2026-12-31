//! 設定の「MCP」。各ツールに、ShoHerd を MCP のサーバーとして登録する。
//!
//! 設定を書き換えるのは各ツールのコマンドで、ShoHerd は自分の行を読むだけにする。

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use shoherd_adapters::{McpEntry, mcp_entry};
use shoherd_core::Harness;

use crate::agent::{Folder, Tool};
use crate::command::{prepare, run};
use crate::open::Destination;
use crate::provider::{ALL, is_used};
use crate::service::{Error, Service, lock};

/// 登録する名前。
const NAME: &str = "shoherd";
const LIMIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub harness: Harness,
    /// 使うコマンドがあるか
    pub installed: bool,
    pub registered: Registered,
}

/// 登録してあるアカウント。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Registered {
    All,
    /// 残りのアカウントからは使えない
    Some,
    None,
}

impl Service {
    pub fn mcp_tools(&self) -> Vec<McpTool> {
        let tool = |harness| McpTool {
            harness,
            installed: self.is_installed(harness),
            registered: self.registered(harness),
        };
        ALL.map(tool).into()
    }

    /// すべてのアカウントで、登録するか外し、そのとおりになったかを返す。
    pub fn register_mcp(&self, harness: Harness, registered: bool) -> Result<bool, Error> {
        self.refuse_if_read_only()?;
        let program = self.ports.desktop.program();
        let program = program.filter(|_| registered);
        if registered && program.is_none() {
            return Err(Error::Misplaced);
        }
        // 同じ設定のファイルを、同時に書き換えさせない。
        let _registering = lock(&self.registering);
        for account in self.mcp_accounts(harness) {
            let entry = self.mcp_entry(harness, &account);
            // 利用者が自分で書いた、動く登録は変えない。
            if registered && entry.as_ref().is_some_and(is_usable) {
                continue;
            }
            let tool = self.tool(harness, &account);
            // Claude Code は同じ名前の登録を断り、Grok は止めた印を残すので、先に外す。
            if entry.is_some() && removal(harness).is_some() {
                self.ports.agent.register(&tool, None);
            }
            if let Some(program) = &program {
                self.ports.agent.register(&tool, Some(program));
            }
        }
        // コマンドが失敗を伝えないこともあるので、設定を読んで確かめる。
        if registered {
            return Ok(self.registered(harness) == Registered::All);
        }
        let mut accounts = self.mcp_accounts(harness).into_iter();
        Ok(accounts.all(|account| self.mcp_entry(harness, &account).is_none()))
    }

    /// 外すコマンドがないツールの、設定のファイルを開く。
    pub fn open_mcp_config(&self, harness: Harness) -> Result<(), Error> {
        let folder = (harness == Harness::OpenCode).then(|| self.homes().opencode_config);
        let folder = folder.ok_or(Error::NotFound)?;
        let mut files = ["opencode.jsonc", "opencode.json"]
            .map(|name| folder.join(name))
            .into_iter();
        let file = files.find(|file| file.is_file()).ok_or(Error::NotFound)?;
        Ok(self.ports.opener.open(&Destination::Text(file))?)
    }

    fn is_installed(&self, harness: Harness) -> bool {
        match self.settings().command(harness) {
            Some(command) => command.is_file(),
            None => self.ports.agent.find(harness).is_some(),
        }
    }

    fn registered(&self, harness: Harness) -> Registered {
        let accounts = self.mcp_accounts(harness);
        let is_registered = |account: &&PathBuf| {
            let entry = self.mcp_entry(harness, account);
            entry.as_ref().is_some_and(is_usable)
        };
        match accounts.iter().filter(is_registered).count() {
            0 => Registered::None,
            count if count == accounts.len() => Registered::All,
            _ => Registered::Some,
        }
    }

    /// ふだん使う場所と、使っている別のアカウントの場所。
    fn mcp_accounts(&self, harness: Harness) -> Vec<PathBuf> {
        let homes = self.homes();
        let main = homes.main(harness);
        let others = homes.of(harness).skip(1);
        // 使われていない場所で動かすと、ツールがそこに設定のファイルを作ってしまう。
        let others = others.filter(|path| is_used(harness, path));
        std::iter::once(main)
            .chain(others)
            .map(Path::to_owned)
            .collect()
    }

    fn mcp_entry(&self, harness: Harness, account: &Path) -> Option<McpEntry> {
        let home = self.ports.home.as_deref()?;
        mcp_entry(harness, &self.homes(), home, account, NAME)
    }
}

/// アプリを動かした後などで、コマンドがなくなっていないか。
fn is_usable(entry: &McpEntry) -> bool {
    let program = entry.command.first().map(Path::new);
    entry.is_on && program.is_some_and(|program| !program.is_absolute() || program.is_file())
}

/// `program` を登録する。`None` なら外す。できたかを返す。
pub(crate) fn register(tool: &Tool, program: Option<&Path>) -> bool {
    let words = match program {
        Some(_) => Some(addition(tool.harness)),
        None => removal(tool.harness),
    };
    // 作業中のプロジェクトの設定に書かせない。
    let (Some(words), Some(mut command), Ok(folder)) = (words, prepare(tool), Folder::new()) else {
        return false;
    };
    command
        .current_dir(&folder.0)
        .arg("mcp")
        .args(words)
        .arg(NAME);
    if let Some(program) = program {
        command.arg("--").arg(program).arg("mcp");
    }
    run(command, "", LIMIT).is_ok()
}

fn addition(harness: Harness) -> &'static [&'static str] {
    match harness {
        Harness::ClaudeCode | Harness::Grok => &["add", "--scope", "user"],
        Harness::Codex | Harness::Agy => &["add"],
        Harness::OpenCode => &["add", "--global"],
    }
}

/// OpenCode には、外すコマンドがない。
fn removal(harness: Harness) -> Option<&'static [&'static str]> {
    match harness {
        Harness::ClaudeCode | Harness::Grok => Some(&["remove", "--scope", "user"]),
        Harness::Codex | Harness::Agy => Some(&["remove"]),
        Harness::OpenCode => None,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// 引数は、本物の CLI で確かめたもの。
    #[test]
    fn each_tool_is_asked_in_its_own_way() {
        let dir = tempfile::tempdir().unwrap();
        let (command, log) = (dir.path().join("tool"), dir.path().join("log"));
        let script = format!("#!/bin/sh\nprintf '%s|' \"$@\" > '{}'\n", log.display());
        fs::write(&command, script).unwrap();
        fs::set_permissions(&command, fs::Permissions::from_mode(0o755)).unwrap();
        let asked = |harness, program: Option<&str>| {
            let _ = fs::remove_file(&log);
            let tool = Tool {
                harness,
                command: Some(command.clone()),
                home: None,
            };
            let is_done = register(&tool, program.map(Path::new));
            is_done.then(|| fs::read_to_string(&log).unwrap())
        };
        let cases = [
            (Harness::ClaudeCode, "--scope|user|"),
            (Harness::Codex, ""),
            (Harness::Agy, ""),
            (Harness::Grok, "--scope|user|"),
            (Harness::OpenCode, "--global|"),
        ];
        for (harness, options) in cases {
            let added = asked(harness, Some("/Apps/Sho Herd"));
            let want = format!("mcp|add|{options}shoherd|--|/Apps/Sho Herd|mcp|");
            assert_eq!(added, Some(want));
            let want = format!("mcp|remove|{options}shoherd|");
            let want = (harness != Harness::OpenCode).then_some(want);
            assert_eq!(asked(harness, None), want);
        }
    }
}
