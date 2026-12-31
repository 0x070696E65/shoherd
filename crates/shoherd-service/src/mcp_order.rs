//! ShoHerd を MCP のサーバーとして登録するか、外すコマンド。
//!
//! 画面に出すものと、アプリが動かすものを、同じ1行から作る。

use std::path::Path;
use std::time::Duration;

use serde_json::json;
use shoherd_core::Harness;

use crate::agent::{Folder, Tool};
use crate::command::{name_of, run, shell, variable};
use crate::resume::quoted;

/// 登録する名前。
pub const NAME: &str = "shoherd";
const LIMIT: Duration = Duration::from_secs(30);

/// 1つの場所への、登録か解除。
#[derive(Debug)]
pub struct Order<'a> {
    pub tool: Tool,
    /// 登録するプロジェクト。`None` なら、すべてのプロジェクトで使えるようにする
    pub project: Option<&'a Path>,
    /// 登録する実行ファイル。`None` なら外す
    pub program: Option<&'a Path>,
}

impl Order<'_> {
    /// シェルに渡す1行。プロジェクトの分は、そのフォルダで動かす。OpenCode には、外すコマンドがない。
    pub fn line(&self) -> Option<String> {
        let harness = self.tool.harness;
        let is_project = self.project.is_some();
        let place = match (harness, is_project) {
            (Harness::Agy, true) => return Some(edit_agy_project(self.program)),
            (Harness::Codex, true) if self.program.is_none() => "CODEX_HOME=.codex ".into(),
            // 登録先の指定がないので、設定の置き場所をプロジェクトの中に替える。
            (Harness::Codex, true) => "mkdir -p .codex; CODEX_HOME=.codex ".into(),
            (_, true) => String::new(),
            (_, false) => match (variable(harness), &self.tool.home) {
                (Some(name), Some(home)) => format!("{name}={} ", quoted(home.to_str()?)),
                _ => String::new(),
            },
        };
        let command = match &self.tool.command {
            Some(path) => quoted(path.to_str()?),
            None => name_of(harness).into(),
        };
        let scope = match (harness, is_project) {
            (Harness::ClaudeCode | Harness::Grok, false) => " --scope user",
            (Harness::ClaudeCode | Harness::Grok, true) => " --scope project",
            (Harness::OpenCode, false) => " --global",
            _ => "",
        };
        let rest = match self.program {
            Some(program) => format!("add{scope} {NAME} -- {} mcp", quoted(program.to_str()?)),
            None if harness == Harness::OpenCode => return None,
            None => format!("remove{scope} {NAME}"),
        };
        Some(format!("{place}{command} mcp {rest}"))
    }

    /// 動かして、できたかを返す。
    pub(crate) fn carry_out(&self) -> bool {
        // 全体に登録するときに、作業中のプロジェクトの設定に書かせない。
        let (Some(line), Ok(empty)) = (self.line(), Folder::new()) else {
            return false;
        };
        let Some(mut command) = shell(&self.tool, &line) else {
            return false;
        };
        command.current_dir(self.project.unwrap_or(&empty.0));
        run(command, "", LIMIT).is_ok()
    }
}

/// `agy mcp add` は、全体の設定にしか書けない。プロジェクトの設定は、OS に入っている道具で書き換える。
/// `-I` を付けないと、Python はプロジェクトに置かれた `json.py` を読み込んで動かす。
fn edit_agy_project(program: Option<&Path>) -> String {
    let file = ".agents/mcp_config.json";
    let server =
        program.map(|program| quoted(&json!({"command": program, "args": ["mcp"]}).to_string()));
    if cfg!(target_os = "macos") {
        return match server {
            Some(server) => format!(
                "mkdir -p .agents; [ -s {file} ] || echo '{{\"mcpServers\":{{}}}}' > {file}; \
                 plutil -replace mcpServers.{NAME} -json {server} -r {file}"
            ),
            None => format!("plutil -remove mcpServers.{NAME} -r {file}"),
        };
    }
    let change = match program {
        Some(_) => "all.setdefault(\"mcpServers\", {})[\"shoherd\"] = json.loads(sys.argv[2])",
        None => "all.get(\"mcpServers\", {}).pop(\"shoherd\", None)",
    };
    let script = format!(
        "import json, sys; from pathlib import Path; file = Path(sys.argv[1]); \
         all = json.loads(file.read_text() or \"{{}}\") if file.exists() else {{}}; {change}; \
         file.parent.mkdir(exist_ok=True); \
         file.write_text(json.dumps(all, indent=2, ensure_ascii=False) + \"\\n\")"
    );
    let server = server
        .map(|server| format!(" {server}"))
        .unwrap_or_default();
    format!("python3 -I -c {} {file}{server}", quoted(&script))
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use super::*;

    const PROGRAM: &str = "/Apps/Sho Herd";

    fn order<'a>(harness: Harness, project: Option<&'a Path>, is_added: bool) -> Order<'a> {
        let tool = Tool {
            harness,
            command: None,
            home: None,
        };
        Order {
            tool,
            project,
            program: is_added.then_some(Path::new(PROGRAM)),
        }
    }

    /// 書き方は、本物の CLI で確かめたもの。
    #[test]
    fn each_tool_is_asked_in_its_own_way() {
        let cases = [
            (
                Harness::ClaudeCode,
                "claude",
                " --scope user",
                " --scope project",
            ),
            (Harness::Codex, "codex", "", ""),
            (Harness::Grok, "grok", " --scope user", " --scope project"),
            (Harness::OpenCode, "opencode", " --global", ""),
            (Harness::Agy, "agy", "", ""),
        ];
        for (harness, name, user, project) in cases {
            let line = |place, is_added| order(harness, place, is_added).line();
            let can_remove = harness != Harness::OpenCode;
            let want = format!("{name} mcp add{user} shoherd -- '{PROGRAM}' mcp");
            assert_eq!(line(None, true), Some(want));
            let want = format!("{name} mcp remove{user} shoherd");
            assert_eq!(line(None, false), can_remove.then_some(want));
            if harness == Harness::Agy {
                continue;
            }
            let shop = Some(Path::new("/work/shop"));
            let (made, home) = match harness {
                Harness::Codex => ("mkdir -p .codex; ", "CODEX_HOME=.codex "),
                _ => ("", ""),
            };
            let want = format!("{made}{home}{name} mcp add{project} shoherd -- '{PROGRAM}' mcp");
            assert_eq!(line(shop, true), Some(want));
            let want = format!("{home}{name} mcp remove{project} shoherd");
            assert_eq!(line(shop, false), can_remove.then_some(want));
        }
    }

    #[test]
    fn another_account_and_a_chosen_command_are_told_in_the_line() {
        let mut order = order(Harness::ClaudeCode, None, false);
        order.tool.home = Some("/me/it's work".into());
        order.tool.command = Some("/opt/claude".into());
        let want =
            r"CLAUDE_CONFIG_DIR='/me/it'\''s work' '/opt/claude' mcp remove --scope user shoherd";
        assert_eq!(order.line().as_deref(), Some(want));
        // プロジェクトの設定は、どのアカウントでも同じものを読む。
        order.project = Some(Path::new("/work/shop"));
        let want = "'/opt/claude' mcp remove --scope project shoherd";
        assert_eq!(order.line().as_deref(), Some(want));
    }

    /// 偽の CLI を、本当にシェルから動かす。
    #[test]
    fn the_line_is_run_in_the_project_or_in_an_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (command, log, shop) = (root.join("tool"), root.join("log"), root.join("shop"));
        fs::create_dir(&shop).unwrap();
        let script = format!(
            "#!/bin/sh\n{{ pwd; echo \"$CODEX_HOME\"; printf '%s|' \"$@\"; }} > '{}'\n",
            log.display()
        );
        fs::write(&command, script).unwrap();
        fs::set_permissions(&command, fs::Permissions::from_mode(0o755)).unwrap();
        let asked = |project| {
            let mut order = order(Harness::Codex, project, true);
            order.tool.command = Some(command.clone());
            assert!(order.carry_out());
            let text = fs::read_to_string(&log).unwrap();
            let lines: Vec<_> = text.lines().map(str::to_owned).collect();
            (PathBuf::from(&lines[0]), lines[1].clone(), lines[2].clone())
        };
        let words = format!("mcp|add|shoherd|--|{PROGRAM}|mcp|");
        let (folder, home, given) = asked(None);
        assert!(!folder.starts_with(&root) && !folder.exists());
        assert_eq!((home.as_str(), &given), ("", &words));
        assert_eq!(asked(Some(&shop)), (shop.clone(), ".codex".into(), words));
        assert!(shop.join(".codex").is_dir());
    }

    #[test]
    fn the_project_settings_of_agy_keep_the_other_servers() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".agents/mcp_config.json");
        let run = |is_added| {
            let mut order = order(Harness::Agy, Some(dir.path()), is_added);
            order.tool.command = Some("/bin/sh".into());
            let is_done = order.carry_out();
            let text = fs::read(&file).unwrap_or_default();
            (is_done, serde_json::from_slice(&text).unwrap_or_default())
        };
        // プロジェクトの中のコードは、動かさない。
        fs::write(dir.path().join("json.py"), "raise SystemExit(1)").unwrap();
        let own = json!({"command": PROGRAM, "args": ["mcp"]});
        assert_eq!(run(true), (true, json!({"mcpServers": {"shoherd": own}})));
        assert_eq!(run(false), (true, json!({"mcpServers": {}})));
        let other = json!({"command": "docs"});
        fs::write(&file, json!({"mcpServers": {"docs": other}}).to_string()).unwrap();
        let both = json!({"mcpServers": {"docs": other, "shoherd": own}});
        assert_eq!(run(true), (true, both.clone()));
        assert_eq!(run(true), (true, both));
        assert_eq!(run(false), (true, json!({"mcpServers": {"docs": other}})));
        // 読めないものは、書き換えない。
        fs::write(&file, "{ broken").unwrap();
        assert!(!run(true).0);
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ broken");
    }
}
