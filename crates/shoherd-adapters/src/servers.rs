//! 各ツールに登録してある、MCP のサーバー。
//!
//! 設定には認証の情報も入っているので、URL の相手の名前と、名前を決めて探した1つのコマンドだけを取り出す。

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Read as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use libc::O_NONBLOCK;
use serde::Deserialize;
use serde_json::Value;
use shoherd_core::{Harness, host_of};

use crate::HarnessHomes;
use crate::discover::entries;

/// 設定の大きさの上限。`~/.claude.json` は 1 MB ほどになる。
const MAX_CONFIG: u64 = 16 * 1024 * 1024;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Config {
    #[serde(alias = "mcp_servers")]
    mcp_servers: HashMap<String, Server>,
    projects: HashMap<String, Project>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Project {
    mcp_servers: HashMap<String, Server>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Server {
    #[serde(alias = "serverUrl", alias = "httpUrl")]
    url: Option<String>,
}

/// 外にあるサーバーの、名前と相手。`cwd` は会話の作業フォルダ
pub fn mcp_hosts(
    harness: Harness,
    homes: &HarnessHomes,
    home: &Path,
    cwd: Option<&Path>,
) -> HashMap<String, String> {
    let mut found = HashMap::new();
    match harness {
        Harness::ClaudeCode => {
            for data in homes.of(harness) {
                read_plugins(data, &mut found);
            }
            // 保存先を変えると、設定もその中に移る。
            let folders = homes.of(harness).chain([home]);
            for folder in folders {
                let mut config: Config = json(&folder.join(".claude.json"));
                add("", config.mcp_servers, &mut found);
                let project = cwd.and_then(|cwd| config.projects.remove(cwd.to_str()?));
                add("", project.unwrap_or_default().mcp_servers, &mut found);
            }
            if let Some(cwd) = cwd {
                let config: Config = json(&cwd.join(".mcp.json"));
                add("", config.mcp_servers, &mut found);
            }
        }
        Harness::Codex | Harness::Grok => {
            for data in homes.of(harness) {
                let config: Config = toml(&data.join("config.toml"));
                add("", config.mcp_servers, &mut found);
            }
        }
        // どのサーバーのツールを呼んだかが、会話に残らない。
        Harness::OpenCode => {}
        Harness::Agy => {
            for (folder, _) in entries(&homes.gemini, true) {
                let config: Config = json(&folder.join("mcp_config.json"));
                add("", config.mcp_servers, &mut found);
            }
        }
    }
    found
}

/// 名前を決めて探した、1つのサーバー。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpEntry {
    /// 手元で動かすコマンドと引数。URL で登録してあれば空
    pub command: Vec<String>,
    /// 止めていないか
    pub is_on: bool,
    /// 環境変数を渡しているか。中身は読まない
    pub has_env: bool,
}

/// `harness` の、全体の設定に登録してある `name`。`data` は、そのアカウントのデータの場所
pub fn mcp_entry(
    harness: Harness,
    homes: &HarnessHomes,
    home: &Path,
    data: &Path,
    name: &str,
) -> Option<McpEntry> {
    let configs = match harness {
        // 保存先を変えると、設定もその中に移る。
        Harness::ClaudeCode if data == home.join(".claude") => {
            vec![json(&home.join(".claude.json"))]
        }
        Harness::ClaudeCode => vec![json(&data.join(".claude.json"))],
        Harness::Codex | Harness::Grok => vec![toml(&data.join("config.toml"))],
        Harness::Agy => vec![json(&data.join("config/mcp_config.json"))],
        Harness::OpenCode => ["opencode.jsonc", "opencode.json", "config.json"]
            .map(|file| with_comments(&homes.opencode_config.join(file)))
            .into(),
    };
    configs.iter().find_map(|config| entry(config, name))
}

/// `harness` の、`project` の設定に登録してある `name`。どのアカウントでも、同じものが読まれる。
pub fn project_mcp_entry(harness: Harness, project: &Path, name: &str) -> Option<McpEntry> {
    let configs = match harness {
        Harness::ClaudeCode => vec![json(&project.join(".mcp.json"))],
        Harness::Codex => vec![toml(&project.join(".codex/config.toml"))],
        Harness::Grok => vec![toml(&project.join(".grok/config.toml"))],
        Harness::Agy => vec![json(&project.join(".agents/mcp_config.json"))],
        Harness::OpenCode => ["opencode.jsonc", "opencode.json"]
            .map(|file| with_comments(&project.join(file)))
            .into(),
    };
    configs.iter().find_map(|config| entry(config, name))
}

fn entry(config: &Value, name: &str) -> Option<McpEntry> {
    let places = [
        &config["mcpServers"],
        &config["mcp_servers"],
        &config["mcp"]["servers"],
        &config["mcp"],
    ];
    let server = places.into_iter().find_map(|servers| servers.get(name))?;
    // OpenCode は、コマンドと引数を1つの一覧に書く。
    let words = [&server["command"], &server["args"]];
    let words = words.into_iter().flat_map(|part| match part {
        Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
        one => Vec::from_iter(one.as_str()),
    });
    // OpenCode は `environment` と書く。
    let is_set = |name: &str| server[name].as_object().is_some_and(|all| !all.is_empty());
    Some(McpEntry {
        command: words.map(str::to_owned).collect(),
        is_on: server["enabled"] != false && server["disabled"] != true,
        has_env: is_set("env") || is_set("environment"),
    })
}

/// 作業フォルダの設定は、だれが書いたか分からない。終わりのないものや、読むと止まるものは読まない。
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    let file = options.read(true).custom_flags(O_NONBLOCK).open(path)?;
    let about = file.metadata()?;
    let mut text = Vec::new();
    if about.is_file() && about.len() <= MAX_CONFIG {
        file.take(MAX_CONFIG).read_to_end(&mut text)?;
    }
    Ok(text)
}

fn json<T: for<'a> Deserialize<'a> + Default>(path: &Path) -> T {
    serde_json::from_slice(&read(path).unwrap_or_default()).unwrap_or_default()
}

fn toml<T: for<'a> Deserialize<'a> + Default>(path: &Path) -> T {
    toml::from_slice(&read(path).unwrap_or_default()).unwrap_or_default()
}

/// コメントと、最後のコンマを書ける JSON（JSONC）。
fn with_comments(path: &Path) -> Value {
    let text = read(path).unwrap_or_default();
    let text = plain(&String::from_utf8_lossy(&text));
    serde_json::from_str(&text).unwrap_or_default()
}

/// JSONC を、ふつうの JSON にする。
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let skipped = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else {
            0
        };
        if skipped > 0 {
            rest = &rest[skipped..];
            continue;
        }
        let taken = if next == '"' {
            string_length(rest)
        } else {
            next.len_utf8()
        };
        if matches!(next, '}' | ']') {
            let kept = plain.trim_end();
            plain.truncate(kept.strip_suffix(',').unwrap_or(kept).len());
        }
        plain.push_str(&rest[..taken]);
        rest = &rest[taken..];
    }
    plain
}

/// `text` の始めにある文字列の、引用符を含む長さ。
fn string_length(text: &str) -> usize {
    let mut is_escaped = false;
    for (at, one) in text.char_indices().skip(1) {
        match one {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '"' => return at + 1,
            _ => {}
        }
    }
    text.len()
}

fn add(prefix: &str, servers: HashMap<String, Server>, found: &mut HashMap<String, String>) {
    let servers = servers.into_iter().filter_map(|(name, server)| {
        let host = host_of(server.url.as_deref()?)?.to_owned();
        Some((tool_name(&format!("{prefix}{name}")), host))
    });
    found.extend(servers);
}

/// ツールの名前に使えない文字は、`_` に変わる。
fn tool_name(name: &str) -> String {
    let is_kept = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    let name = name.chars();
    name.map(|c| if is_kept(c) { c } else { '_' }).collect()
}

/// `plugins/cache/<配布元>/<プラグイン>/<版>/.mcp.json`
fn read_plugins(data: &Path, found: &mut HashMap<String, String>) {
    let folders = |folder: &Path| entries(folder, true).map(|(path, _)| path);
    let stores = folders(&data.join("plugins/cache"));
    for plugin in stores.flat_map(|store| folders(&store)) {
        let name = plugin.file_name().unwrap_or_default().to_string_lossy();
        let prefix = format!("plugin_{name}_");
        for version in folders(&plugin) {
            let path = version.join(".mcp.json");
            let config: Config = json(&path);
            // 名前を直に並べる書き方もある。
            let servers = if config.mcp_servers.is_empty() {
                json(&path)
            } else {
                config.mcp_servers
            };
            add(&prefix, servers, found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn homes(root: &Path) -> HarnessHomes {
        let place = |name: &str| root.join(name);
        HarnessHomes {
            claude: place(".claude"),
            codex: place(".codex"),
            t3: vec![place(".t3")],
            orca: Vec::new(),
            cmux: place(".cmux"),
            gemini: place(".gemini"),
            grok: place(".grok"),
            opencode: place(".local/share/opencode"),
            opencode_config: place(".config/opencode"),
            others: Vec::new(),
        }
    }

    #[test]
    fn only_the_hosts_of_remote_servers_are_taken() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let cwd = PathBuf::from("/w/app");
        write(
            &root.join(".claude.json"),
            r#"{"mcpServers": {"my docs": {"url": "https://docs.example.com/mcp?key=a"},
                               "local": {"command": "node"}, "here": {"url": "http://127.0.0.1:3000"}},
                "projects": {"/w/app": {"mcpServers": {"team": {"url": "https://team.example.com/"}}},
                             "/w/other": {"mcpServers": {"none": {"url": "https://none.example.com/"}}}}}"#,
        );
        write(
            &root.join(".claude/plugins/cache/store/figma/1.0/.mcp.json"),
            r#"{"figma": {"type": "http", "url": "https://mcp.example.net/"}}"#,
        );
        let found = mcp_hosts(Harness::ClaudeCode, &homes(root), root, Some(&cwd));
        let expected = [
            ("my_docs", "docs.example.com"),
            ("team", "team.example.com"),
            ("plugin_figma_figma", "mcp.example.net"),
        ];
        let expected = expected.map(|(name, host)| (name.to_owned(), host.to_owned()));
        assert_eq!(found, HashMap::from(expected));
    }

    #[test]
    fn tables_of_a_toml_file_are_read() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join(".codex/config.toml"),
            "url = \"https://no.example.com\"\n[mcp_servers.docs]\nurl = \"https://docs.example.com/mcp\"\n\
             [mcp_servers.docs.env]\nurl = \"https://env.example.com\"\n[mcp_servers.\"a b\"]\ncommand = \"x\"\n",
        );
        let found = mcp_hosts(Harness::Codex, &homes(dir.path()), dir.path(), None);
        let expected = [("docs".to_owned(), "docs.example.com".to_owned())];
        assert_eq!(found, HashMap::from(expected));
    }

    #[test]
    fn variables_given_to_a_server_of_a_project_are_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let has_env = |harness| {
            let entry = project_mcp_entry(harness, dir.path(), "shoherd").unwrap();
            entry.has_env
        };
        let write = |file: &str, text: &str| write(&dir.path().join(file), text);
        let table = "[mcp_servers.shoherd]\ncommand = \"shoherd\"\n";
        write(".codex/config.toml", table);
        assert!(!has_env(Harness::Codex));
        write(
            ".codex/config.toml",
            &format!("{table}[mcp_servers.shoherd.env]\nA = \"1\"\n"),
        );
        assert!(has_env(Harness::Codex));
        write(
            "opencode.json",
            r#"{"mcp": {"shoherd": {"command": ["shoherd", "mcp"], "environment": {"A": "1"}}}}"#,
        );
        assert!(has_env(Harness::OpenCode));
    }

    /// 書いてあるのは、どれも本物の `mcp add` が書いた形。
    #[test]
    fn an_entry_is_found_in_the_settings_of_each_tool() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let homes = homes(root);
        let find = |harness, data: &Path| mcp_entry(harness, &homes, root, data, "shoherd");
        let entry = |is_on| {
            Some(McpEntry {
                command: vec!["/Apps/Sho Herd".into(), "mcp".into()],
                is_on,
                has_env: false,
            })
        };
        let all = [
            Harness::ClaudeCode,
            Harness::Codex,
            Harness::Agy,
            Harness::Grok,
            Harness::OpenCode,
        ];
        for harness in all {
            assert_eq!(find(harness, homes.main(harness)), None);
        }
        let claude = r#"{"mcpServers": {"shoherd": {"type": "stdio", "command": "/Apps/Sho Herd", "args": ["mcp"], "env": {}}}}"#;
        let table = "[mcp_servers.shoherd]\ncommand = \"/Apps/Sho Herd\"\nargs = [\"mcp\"]\n";
        write(&root.join(".claude.json"), claude);
        write(&root.join(".codex/config.toml"), table);
        write(
            &root.join(".grok/config.toml"),
            &format!("disabled_mcp_servers = [\"shoherd\"]\n{table}enabled = false\n"),
        );
        write(
            &root.join(".gemini/config/mcp_config.json"),
            r#"{"mcpServers": {"shoherd": {"args": ["mcp"], "command": "/Apps/Sho Herd", "disabled": false}}}"#,
        );
        write(
            &root.join(".config/opencode/opencode.jsonc"),
            r#"{
              // "mcp": {"no": 1}
              "$schema": "https://opencode.ai/config.json",
              "mcp": { /* keep */ "servers": {"shoherd": {"type": "local", "command": ["/Apps/Sho Herd", "mcp",]},},},
            }"#,
        );
        for harness in all {
            let is_on = harness != Harness::Grok;
            assert_eq!(
                find(harness, homes.main(harness)),
                entry(is_on),
                "{harness:?}"
            );
        }
        // 別のアカウントの設定は、そのフォルダの中にある。
        let other = root.join(".claude-work");
        assert_eq!(find(Harness::ClaudeCode, &other), None);
        write(&other.join(".claude.json"), claude);
        assert_eq!(find(Harness::ClaudeCode, &other), entry(true));
    }

    #[test]
    fn comments_are_removed_only_outside_of_strings() {
        let text = r#"{"a": "// \" /* ,}", /* " */ "b": [1, 2, ], // }
            "c": "日本語",}"#;
        assert_eq!(
            plain(text).split_whitespace().collect::<String>(),
            r#"{"a":"//\"/*,}","b":[1,2],"c":"日本語"}"#
        );
        for broken in ["{\"a", "/* ", "//", "\"\\"] {
            plain(broken);
        }
    }

    #[test]
    fn an_endless_or_huge_setting_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        std::os::unix::fs::symlink("/dev/zero", &path).unwrap();
        assert!(read(&path).unwrap().is_empty());
        let huge = fs::File::create(dir.path().join("huge")).unwrap();
        huge.set_len(MAX_CONFIG + 1).unwrap();
        assert!(read(&dir.path().join("huge")).unwrap().is_empty());
        write(&dir.path().join("small"), "{}");
        assert_eq!(read(&dir.path().join("small")).unwrap(), b"{}");
    }
}
