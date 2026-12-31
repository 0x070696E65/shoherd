//! 各ツールが自分のために置いているデータの場所と、ディスクの使用量。
//!
//! 名前と大きさだけを調べ、中身は読まない。会話履歴、エージェントメモリ、作業ツリーは別に数えるので除く。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use shoherd_core::{DiskKind, DiskSource, Harness, Millis};

use crate::HarnessHomes;
use crate::disk::{folders_in_other_views, size_without};
use crate::tally::Tally;

/// 1つのツールの、1つの種類のデータ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolData {
    pub source: DiskSource,
    pub kind: DiskKind,
    /// 代表の場所。1か所だけなら、その場所
    pub location: PathBuf,
    /// ディスク上で実際に使っている量
    pub bytes: u64,
    pub modified_at: Millis,
    /// 場所ごとの内訳。大きい順
    pub parts: Vec<(PathBuf, u64)>,
}

/// アプリのデータを置くフォルダ。
#[cfg(target_os = "macos")]
const DATA: &str = "Library/Application Support";
#[cfg(not(target_os = "macos"))]
const DATA: &str = ".config";
#[cfg(target_os = "macos")]
const CACHE: &str = "Library/Caches";
#[cfg(not(target_os = "macos"))]
const CACHE: &str = ".cache";

/// Claude のデスクトップアプリのデータの場所。
pub fn claude_desktop_home(home: &Path) -> PathBuf {
    home.join(DATA).join("Claude")
}

/// `home` は利用者のホーム。結果は大きい順ではない。
pub fn tool_data(
    homes: &HarnessHomes,
    home: &Path,
    sources: &[DiskSource],
    tally: &Tally,
) -> Vec<ToolData> {
    let data = |name: &str| home.join(DATA).join(name);
    // 中身を1段ずつ分けて数える場所。最初のものを、そのツールの代表の場所とする。
    let opened = [
        (DiskSource::ClaudeCode, homes.claude.clone()),
        (DiskSource::Codex, homes.codex.clone()),
        (DiskSource::Codex, data("Codex")),
        (DiskSource::T3Code, data("t3code-v2")),
        (DiskSource::ClaudeDesktop, claude_desktop_home(home)),
        (DiskSource::Cmux, homes.cmux.clone()),
        (DiskSource::Cmux, data("cmux")),
        (DiskSource::Cmux, data("com.cmuxterm.app")),
        (DiskSource::Orca, home.join(".orca")),
        (DiskSource::Agy, homes.gemini.join("antigravity-cli")),
        (DiskSource::Agy, homes.gemini.join("antigravity")),
        (DiskSource::Agy, data("Antigravity")),
        (DiskSource::Grok, homes.grok.clone()),
        (DiskSource::OpenCode, homes.opencode.clone()),
        (DiskSource::OpenCode, homes.opencode_config.clone()),
        (DiskSource::OpenCode, home.join(".local/state/opencode")),
    ];
    let others = homes.others.iter().filter_map(|(harness, path)| {
        let source = match harness {
            Harness::ClaudeCode => DiskSource::ClaudeCode,
            Harness::Codex => DiskSource::Codex,
            Harness::Agy | Harness::Grok | Harness::OpenCode => return None,
        };
        Some((source, path.clone()))
    });
    let t3 = homes.t3.iter();
    let t3 = t3.flat_map(|home| [home.clone(), home.join("userdata")]);
    let t3 = t3.map(|path| (DiskSource::T3Code, path));
    let orca = homes.orca.iter();
    let orca = orca.map(|path| (DiskSource::Orca, path.clone()));
    let opened: Vec<_> = t3.chain(orca).chain(opened).chain(others).collect();

    let mut places = Vec::new();
    for (source, root) in &opened {
        for path in children(root) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if !is_counted_elsewhere(*source, &name) {
                places.push((*source, kind_of(&name), path));
            }
        }
    }
    places.extend(whole_places(home));
    places.retain(|(source, _, _)| sources.contains(source));
    tally.expect(places.len());

    // agy は、T3 Code のフォルダの奥にも会話を置く。
    let skip = folders_in_other_views(homes);
    let mut found: BTreeMap<(DiskSource, DiskKind), ToolData> = BTreeMap::new();
    for (source, kind, path) in places {
        let size = size_without(&path, &skip);
        tally.finish();
        if size.files == 0 {
            continue;
        }
        let data = found.entry((source, kind)).or_insert_with(|| ToolData {
            source,
            kind,
            location: PathBuf::new(),
            bytes: 0,
            modified_at: 0,
            parts: Vec::new(),
        });
        data.bytes += size.allocated;
        data.modified_at = data.modified_at.max(size.modified_at);
        data.parts.push((path, size.allocated));
    }
    for data in found.values_mut() {
        data.parts
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let main = opened.iter().find(|(source, _)| *source == data.source);
        data.location = match (&data.parts[..], main) {
            ([_, _, ..], Some((_, root))) => root.clone(),
            (parts, _) => parts
                .first()
                .map(|(path, _)| path.clone())
                .unwrap_or_default(),
        };
    }
    found.into_values().collect()
}

/// 全体を1つの種類として数える場所。
fn whole_places(home: &Path) -> Vec<(DiskSource, DiskKind, PathBuf)> {
    let cache = |name: &str| home.join(CACHE).join(name);
    vec![
        (
            DiskSource::ClaudeCode,
            DiskKind::Program,
            home.join(".local/share/claude"),
        ),
        (
            DiskSource::ClaudeCode,
            DiskKind::Cache,
            cache("claude-cli-nodejs"),
        ),
        // macOS でも、ここに置く。
        (
            DiskSource::Codex,
            DiskKind::Program,
            home.join(".cache/codex-runtimes"),
        ),
        (DiskSource::Codex, DiskKind::Cache, cache("Codex")),
        (
            DiskSource::Codex,
            DiskKind::Cache,
            cache("com.openai.codex"),
        ),
        (DiskSource::T3Code, DiskKind::Cache, cache("t3code-updater")),
        (
            DiskSource::T3Code,
            DiskKind::Cache,
            cache("com.t3tools.t3code"),
        ),
        (
            DiskSource::ClaudeDesktop,
            DiskKind::Cache,
            cache("com.anthropic.claudefordesktop"),
        ),
        (
            DiskSource::ClaudeDesktop,
            DiskKind::Log,
            home.join("Library/Logs/Claude"),
        ),
        (DiskSource::Cmux, DiskKind::Cache, cache("cmux")),
        (DiskSource::Cmux, DiskKind::Cache, cache("com.cmuxterm.app")),
        (
            DiskSource::Orca,
            DiskKind::Program,
            home.join(".local/share/orca-server"),
        ),
        (DiskSource::Orca, DiskKind::Cache, cache("orca-updater")),
        (
            DiskSource::Orca,
            DiskKind::Cache,
            cache("com.stablyai.orca"),
        ),
        (
            DiskSource::Agy,
            DiskKind::Cache,
            cache("com.google.antigravity"),
        ),
        (
            DiskSource::Agy,
            DiskKind::Log,
            home.join("Library/Logs/Antigravity"),
        ),
        // macOS でも、ここに置く。
        (
            DiskSource::OpenCode,
            DiskKind::Cache,
            home.join(".cache/opencode"),
        ),
        (
            DiskSource::OpenCode,
            DiskKind::Program,
            home.join(".opencode"),
        ),
    ]
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

/// 会話履歴、エージェントメモリ、作業ツリーの保存先と、別に開いて数える場所。
fn is_counted_elsewhere(source: DiskSource, name: &str) -> bool {
    match source {
        DiskSource::ClaudeCode => name == "projects",
        DiskSource::Codex => {
            ["sessions", "archived_sessions"].contains(&name) || name.starts_with("memories")
        }
        DiskSource::T3Code => ["worktrees", "userdata"].contains(&name),
        // 会話とエージェントメモリは、フォルダの場所を調べて別に除く。
        DiskSource::ClaudeDesktop
        | DiskSource::Cmux
        | DiskSource::Orca
        | DiskSource::Agy
        | DiskSource::Grok
        | DiskSource::OpenCode => false,
    }
}

/// 名前から分かる範囲で分ける。分からないものは「そのほか」にする。
fn kind_of(name: &str) -> DiskKind {
    let name = name.to_lowercase();
    let database = name.trim_end_matches("-wal").trim_end_matches("-shm");
    if [".sqlite", ".sqlite3", ".db"]
        .iter()
        .any(|end| database.ends_with(end))
    {
        return DiskKind::Sqlite;
    }
    match name.as_str() {
        "vm_bundles" | "claude-code-vm" => DiskKind::VirtualMachine,
        ".tmp" | "tmp" | "shared dictionary" => DiskKind::Cache,
        "plugins" | "skills" | "packages" | "vendor_imports" | "computer-use" | "tools"
        | "runtime" | "bin" | "claude-code" | "claude extensions" | "downloads" | "security"
        | "agent-runtimes" | "speech-models" => DiskKind::Program,
        "attachments" | "generated_images" | "browser-artifacts" | "uploads" => {
            DiskKind::Attachment
        }
        "logs" | "log" | "debug" | "telemetry" | "crashpad" | "sentry" => DiskKind::Log,
        _ if name.contains("cache") => DiskKind::Cache,
        _ => DiskKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::size_of;

    fn homes_in(home: &Path) -> HarnessHomes {
        HarnessHomes {
            claude: home.join(".claude"),
            codex: home.join(".codex"),
            t3: vec![home.join(".t3")],
            orca: vec![home.join("orca")],
            cmux: home.join(".cmuxterm"),
            gemini: home.join(".gemini"),
            grok: home.join(".grok"),
            opencode: home.join(".local/share/opencode"),
            opencode_config: home.join(".config/opencode"),
            others: Vec::new(),
        }
    }

    #[test]
    fn data_is_grouped_by_tool_and_kind_without_conversations() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let homes = homes_in(home);
        let write = |path: PathBuf, size: usize| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![1; size]).unwrap();
        };
        write(homes.claude.join("projects/a/s.jsonl"), 9000);
        write(homes.claude.join("plugins/a/b"), 9000);
        write(homes.codex.join("sessions/s.jsonl"), 9000);
        write(homes.codex.join("memories_v2/m.md"), 9000);
        write(homes.codex.join("a.sqlite"), 9000);
        write(homes.codex.join("a.sqlite-wal"), 100);
        write(homes.t3[0].join("worktrees/w/f"), 9000);
        write(homes.t3[0].join("userdata/logs/l"), 9000);
        write(claude_desktop_home(home).join("vm_bundles/v"), 90_000);
        write(claude_desktop_home(home).join("Code Cache/c"), 9000);
        write(claude_desktop_home(home).join("GPUCache/c"), 90_000);
        write(homes.cmux.join("events.jsonl"), 9000);
        write(homes.cmux.join("journal.sqlite3-wal"), 9000);
        write(home.join(".orca/agents.db"), 9000);
        write(homes.orca[0].join("orchestration.db"), 9000);
        write(home.join(".local/share/orca-server/versions/1"), 9000);
        write(home.join(".cache/codex-runtimes/a"), 9000);
        write(home.join(".local/share/claude/versions/1"), 9000);
        write(
            homes.t3[0].join("userdata/providers/antigravity/a/antigravity-acp/conversations/c.db"),
            9000,
        );
        write(
            homes.t3[0].join("userdata/providers/antigravity/a/antigravity-acp/bin/agy"),
            9000,
        );
        write(homes.gemini.join("antigravity-cli/brain/c/t.jsonl"), 9000);
        write(homes.gemini.join("antigravity-cli/settings.json"), 9000);
        write(homes.gemini.join("antigravity/log/a.log"), 9000);
        write(homes.gemini.join("tmp/other"), 9000);
        write(homes.grok.join("sessions/w/g/events.jsonl"), 9000);
        write(homes.grok.join("sessions/session_search.sqlite"), 9000);
        write(homes.grok.join("downloads/grok"), 9000);
        write(homes.grok.join("memory-v2/global/topics/a.md"), 90_000);
        write(homes.opencode.join("files/memory/a.md"), 90_000);
        write(homes.opencode.join("files/docs/a.md"), 9000);

        let all = [
            DiskSource::ClaudeCode,
            DiskSource::Codex,
            DiskSource::T3Code,
            DiskSource::ClaudeDesktop,
            DiskSource::Cmux,
            DiskSource::Orca,
            DiskSource::Agy,
            DiskSource::Grok,
            DiskSource::OpenCode,
        ];
        let found = tool_data(&homes, home, &all, &Tally::new(&|_| {}));
        let names: Vec<_> = found
            .iter()
            .map(|data| (data.source, data.kind, data.parts.len()))
            .collect();
        assert_eq!(
            names,
            [
                (DiskSource::ClaudeCode, DiskKind::Program, 2),
                (DiskSource::Codex, DiskKind::Sqlite, 2),
                (DiskSource::Codex, DiskKind::Program, 1),
                (DiskSource::T3Code, DiskKind::Log, 1),
                (DiskSource::T3Code, DiskKind::Other, 1),
                (DiskSource::ClaudeDesktop, DiskKind::VirtualMachine, 1),
                (DiskSource::ClaudeDesktop, DiskKind::Cache, 2),
                (DiskSource::Cmux, DiskKind::Sqlite, 1),
                (DiskSource::Cmux, DiskKind::Other, 1),
                (DiskSource::Orca, DiskKind::Sqlite, 2),
                (DiskSource::Orca, DiskKind::Program, 1),
                (DiskSource::Agy, DiskKind::Log, 1),
                (DiskSource::Agy, DiskKind::Other, 1),
                (DiskSource::Grok, DiskKind::Program, 1),
                (DiskSource::Grok, DiskKind::Other, 1),
                (DiskSource::OpenCode, DiskKind::Other, 1),
            ]
        );
        // 1か所だけならその場所、2か所以上ならそのツールの代表の場所にする。
        assert_eq!(found[0].location, homes.claude);
        assert_eq!(found[2].location, home.join(".cache/codex-runtimes"));
        // 同じフォルダにあっても、会話だけを除く。
        assert!((9000..90_000).contains(&found[4].bytes));
        assert!((9000..90_000).contains(&found[15].bytes));
        assert_eq!(found[6].location, claude_desktop_home(home));
        assert!(found[6].parts[0].0.ends_with("GPUCache"));
        assert!(found[6].bytes >= 99_000);
        assert_eq!(
            tool_data(&homes, home, &[DiskSource::Codex], &Tally::new(&|_| {})).len(),
            2
        );
    }

    /// 仮想マシンのファイルは、見かけの大きさの一部しかディスクを使っていないことがある。
    #[cfg(unix)]
    #[test]
    fn holes_in_a_file_are_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let file = fs::File::create(dir.path().join("disk.img")).unwrap();
        file.set_len(1 << 30).unwrap();
        let size = size_of(dir.path());
        assert_eq!(size.bytes, 1 << 30);
        assert!(size.allocated < 1 << 20, "{}", size.allocated);
    }
}
