//! コマンドと MCP のテストが使う、作り物のホーム。

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use shoherd_e2e::scenario::{self, Scenario};
use shoherd_e2e::world::{MINUTE, World, claude};
use tempfile::TempDir;

/// 画面と同じ匿名のデータがあるホーム。
pub struct Home {
    pub world: World,
    pub path: PathBuf,
    _open: Scenario,
    _dir: TempDir,
}

impl Home {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let world = World::new(dir.path()).unwrap();
        let open = scenario::build(&world);
        let path = world.root.join("work");
        for name in ["claude", "codex", "gemini", "grok", "t3"] {
            symlink(world.root.join(name), path.join(format!(".{name}"))).unwrap();
        }
        fs::create_dir_all(path.join(".local/share")).unwrap();
        symlink(
            world.root.join("opencode"),
            path.join(".local/share/opencode"),
        )
        .unwrap();
        Self {
            world,
            path,
            _open: open,
            _dir: dir,
        }
    }
}

/// 秘密と制御文字を含む会話。
pub fn talk(home: &Home, id: &str, count: usize) {
    let repo = home.world.repo("web-ui");
    let mut lines = Vec::new();
    for number in 1..=count {
        let at = i64::try_from(count - number).unwrap() * MINUTE;
        let asked = format!("{number}番目の依頼\npassword=hunter2 \u{1b}[2J");
        lines.push(claude::prompt(at, &repo, id, &asked));
        lines.push(claude::reply(at, &format!("{number}番目の返事")));
    }
    let lines = claude::chain(lines);
    home.world
        .append(&home.world.claude_log(&repo, id), &lines, 0);
}
