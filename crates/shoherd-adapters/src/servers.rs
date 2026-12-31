//! MCP のサーバーの相手。
//!
//! 設定には認証の情報も入っているので、URL の相手の名前だけを取り出す。

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Read as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use libc::O_NONBLOCK;
use serde::Deserialize;
use shoherd_core::{Harness, host_of};

use crate::HarnessHomes;
use crate::discover::entries;

/// 設定の大きさの上限。`~/.claude.json` は 1 MB ほどになる。
const MAX_CONFIG: u64 = 16 * 1024 * 1024;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Config {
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
                let text = read(&data.join("config.toml")).unwrap_or_default();
                found.extend(in_toml(&String::from_utf8_lossy(&text)));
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

/// `[mcp_servers.名前]` の下の `url`
fn in_toml(text: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let mut server = None;
    for line in text.lines().map(str::trim) {
        if let Some(table) = line.strip_prefix('[') {
            let name = table.strip_prefix("mcp_servers.");
            let name = name.and_then(|name| name.strip_suffix(']'));
            // その下の表には、環境変数などが入る。
            let name = name.filter(|name| name.starts_with('"') || !name.contains('.'));
            server = name.map(|name| name.trim_matches('"'));
        } else if let Some(server) = server
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "url"
            && let Some(host) = host_of(value)
        {
            found.insert(server.to_owned(), host.to_owned());
        }
    }
    found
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
        let text = "url = \"https://no.example.com\"\n[mcp_servers.docs]\nurl = \"https://docs.example.com/mcp\"\n\
                    [mcp_servers.docs.env]\nurl = \"https://env.example.com\"\n[mcp_servers.\"a b\"]\ncommand = \"x\"\n";
        let expected = [("docs".to_owned(), "docs.example.com".to_owned())];
        assert_eq!(in_toml(text), HashMap::from(expected));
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
