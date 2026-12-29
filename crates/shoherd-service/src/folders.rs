//! エージェントが作ったフォルダを、動いているプロセスが使っているか。

use std::collections::HashSet;
use std::path::Path;

use shoherd_adapters::{
    MadeFolder, ProcessInfo, ProcessTable, is_agy, is_codex, is_grok, is_opencode,
};

use crate::monitor::Running;
use crate::processes::recorded_process;

const SHELLS: [&str; 7] = ["zsh", "bash", "sh", "fish", "dash", "ksh", "nu"];

/// フォルダを使っているか、これから使うかもしれないプロセスがあるか。確かめられないときも `true`
///
/// 開発サーバーやビルドは、フォルダそのものではなく、作り直す元がある場所で動いている。
pub fn uses_folder(running: &Running, folder: &MadeFolder) -> bool {
    let Some(table) = &running.table else {
        return true;
    };
    let idle = idle_processes(running, table);
    running.places.iter().any(|place| {
        let is_in =
            |path: Option<&Path>, dir: &Path| path.is_some_and(|path| path.starts_with(dir));
        if is_in(place.program.as_deref(), &folder.path)
            || is_in(place.cwd.as_deref(), &folder.path)
            || place
                .files
                .iter()
                .any(|file| file.starts_with(&folder.path))
        {
            return true;
        }
        let is_near = is_in(place.cwd.as_deref(), &folder.project);
        table.get(place.pid).is_some_and(|process| {
            is_near && !idle.contains(&place.pid)
                || mentions(process, place.cwd.as_deref(), folder, is_near)
        })
    })
}

/// 引数にフォルダの場所が書かれているか。近くで動いていれば、途中の名前だけでも見る。
fn mentions(process: &ProcessInfo, cwd: Option<&Path>, folder: &MadeFolder, is_near: bool) -> bool {
    let name = folder.path.file_name().unwrap_or_default();
    let full = folder.path.to_string_lossy();
    process.args.iter().any(|arg| {
        // `--data=results` のような形でも渡される。
        let value = arg.rsplit('=').next().unwrap_or_default();
        arg.contains(&*full)
            || cwd.is_some_and(|cwd| cwd.join(value).starts_with(&folder.path))
            || is_near
                && Path::new(arg)
                    .components()
                    .any(|part| part.as_os_str() == name)
    })
}

/// 開いているだけでは、フォルダを使わないプロセス。
///
/// 進行中のセッションは別に調べるので、ハーネスと、ハーネスがつなぐ MCP サーバーは数えない。
fn idle_processes(running: &Running, table: &ProcessTable) -> HashSet<u32> {
    let claude = running.claude.iter().flatten();
    let mut idle: HashSet<_> = claude
        .filter_map(|record| recorded_process(record, table))
        .map(|process| process.pid)
        .collect();
    for process in table.iter() {
        // スクリプトを渡されたものは、入力を待っているのではない。
        let is_shell = SHELLS.contains(&process.name.trim_start_matches('-'))
            && process.args.iter().skip(1).all(|arg| arg.starts_with('-'));
        if is_shell
            || is_codex(process)
            || is_agy(process)
            || is_grok(process)
            || is_opencode(process)
        {
            idle.insert(process.pid);
        }
        if process.args.iter().any(|arg| arg.contains("mcp")) {
            idle.insert(process.pid);
            let children = table.descendants(process.pid, |_| false);
            idle.extend(children.iter().map(|child| child.pid));
        }
    }
    idle
}
