//! IP アドレスの名前。
//!
//! 通信からは IP アドレスしか分からないので、名前を DNS に聞く。会話の内容は送らない。

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use serde::{Deserialize, Serialize};
use shoherd_adapters::Resolver;
use shoherd_core::Millis;

use super::log::replace;
use crate::service::lock;

/// 同じ名前を聞き直すまでの時間。答えの IP アドレスは入れ替わる
const AGAIN: Millis = 60_000;
/// 名前がなかった IP アドレスを、もう一度聞くまでの時間。
const RETRY: Millis = 60 * 60_000;

/// どの会話でも使うことがある相手。IP アドレスからは名前が分からないものが多い
const COMMON: [&str; 31] = [
    "api.anthropic.com",
    "mcp-proxy.anthropic.com",
    "bridge.claudeusercontent.com",
    "chatgpt.com",
    "ab.chatgpt.com",
    "api.openai.com",
    "cloudcode-pa.googleapis.com",
    "daily-cloudcode-pa.googleapis.com",
    "generativelanguage.googleapis.com",
    "play.googleapis.com",
    "cli-chat-proxy.grok.com",
    "api.x.ai",
    "opencode.ai",
    "openrouter.ai",
    "api.githubcopilot.com",
    "http-intake.logs.us5.datadoghq.com",
    "api.mixpanel.com",
    "github.com",
    "api.github.com",
    "codeload.github.com",
    "objects.githubusercontent.com",
    "raw.githubusercontent.com",
    "gitlab.com",
    "registry.npmjs.org",
    "index.crates.io",
    "static.crates.io",
    "pypi.org",
    "files.pythonhosted.org",
    "formulae.brew.sh",
    "ghcr.io",
    "registry-1.docker.io",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Known {
    /// 確からしい順。分からなければ空
    names: Vec<String>,
    asked_at: Millis,
    /// IP アドレスから引いた名前だけか。`ec2-….amazonaws.com` のような、借り先の名前のことがある
    #[serde(default)]
    is_guess: bool,
}

#[derive(Default)]
struct Book {
    known: HashMap<String, Known>,
    /// 名前ごとの、最後に聞いた時刻
    hosts: HashMap<String, Millis>,
    is_asking: bool,
    version: u64,
}

pub struct Names {
    path: PathBuf,
    resolver: Arc<dyn Resolver>,
    book: Mutex<Book>,
}

impl Names {
    pub fn open(path: PathBuf, resolver: Arc<dyn Resolver>) -> Self {
        let known = std::fs::read(&path).unwrap_or_default();
        let known = serde_json::from_slice(&known).unwrap_or_default();
        let book = Mutex::new(Book {
            known,
            ..Book::default()
        });
        Self {
            path,
            resolver,
            book,
        }
    }

    /// 新しい名前が分かるたびに変わる。
    pub fn version(&self) -> u64 {
        lock(&self.book).version
    }

    pub fn all(&self) -> HashMap<String, Vec<String>> {
        let book = lock(&self.book);
        let known = book.known.iter();
        known
            .filter(|(_, known)| !known.names.is_empty())
            .map(|(address, known)| (address.clone(), known.names.clone()))
            .collect()
    }

    /// 聞いたことがないか、もう一度聞いてよい IP アドレス。
    pub fn unknown(&self, addresses: HashSet<String>, now: Millis) -> Vec<IpAddr> {
        let book = lock(&self.book);
        let is_new = |address: &String| {
            let known = book.known.get(address);
            known.is_none_or(|known| known.names.is_empty() && now - known.asked_at > RETRY)
        };
        let addresses = addresses.into_iter().filter(is_new);
        let addresses = addresses.filter_map(|address| address.parse().ok());
        addresses.filter(is_public).collect()
    }

    /// `addresses` か、まだ聞いていない名前があれば、裏で聞く。
    ///
    /// `hosts` は、ふだんの相手のほかに試す名前。通信した後で分かることもある。
    pub fn ask(self: &Arc<Self>, addresses: Vec<IpAddr>, hosts: &[String], now: Millis) {
        let mut book = lock(&self.book);
        let is_first = |host: &&String| !book.hosts.contains_key(*host);
        let hosts: Vec<String> = if addresses.is_empty() {
            hosts.iter().filter(is_first).cloned().collect()
        } else {
            let hosts = hosts.iter().map(String::as_str);
            let is_due = |host: &&str| {
                let asked_at = book.hosts.get(*host);
                asked_at.is_none_or(|asked_at| now - asked_at > AGAIN)
            };
            let hosts = COMMON.into_iter().chain(hosts).filter(is_due);
            hosts.map(str::to_owned).collect()
        };
        if book.is_asking || (addresses.is_empty() && hosts.is_empty()) {
            return;
        }
        book.is_asking = true;
        drop(book);
        let names = Arc::clone(self);
        let asking = thread::Builder::new().name("names".into());
        let asking = asking.spawn(move || names.look_up(&addresses, hosts, now));
        if asking.is_err() {
            lock(&self.book).is_asking = false;
        }
    }

    fn look_up(&self, addresses: &[IpAddr], hosts: Vec<String>, now: Millis) {
        for host in hosts {
            let found = self.resolver.addresses(&host);
            let mut book = lock(&self.book);
            for address in found {
                let known = book.known.entry(address.to_string()).or_default();
                known.asked_at = now;
                if std::mem::take(&mut known.is_guess) {
                    known.names.clear();
                }
                if !known.names.contains(&host) {
                    known.names.push(host.clone());
                }
            }
            book.hosts.insert(host, now);
        }
        for address in addresses {
            let key = address.to_string();
            let is_known = |book: &Book| {
                let known = book.known.get(&key);
                known.is_some_and(|known| !known.names.is_empty())
            };
            if is_known(&lock(&self.book)) {
                continue;
            }
            // IP アドレスの持ち主は、どんな名前でも名乗れる。名前からも同じ IP アドレスになるものだけを使う。
            let name = self.resolver.name(*address);
            let name = name.filter(|name| self.resolver.addresses(name).contains(address));
            let known = Known {
                is_guess: name.is_some(),
                names: name.into_iter().collect(),
                asked_at: now,
            };
            lock(&self.book).known.insert(key, known);
        }
        let mut book = lock(&self.book);
        book.is_asking = false;
        book.version += 1;
        if let Ok(text) = serde_json::to_string(&book.known) {
            let _ = replace(&self.path, &text);
        }
    }

    /// `since` より前に聞いたものを忘れる。
    pub fn forget(&self, since: Millis) {
        lock(&self.book)
            .known
            .retain(|_, known| known.asked_at >= since);
    }
}

/// 家や会社の中の相手は、外の DNS に聞かない。
fn is_public(address: &IpAddr) -> bool {
    let is_v4 = |address: &Ipv4Addr| {
        !(address.is_private()
            || address.is_loopback()
            || address.is_link_local()
            || address.is_multicast()
            || address.is_unspecified()
            || address.is_broadcast())
    };
    let is_v6 = |address: &Ipv6Addr| {
        !(address.is_loopback()
            || address.is_unique_local()
            || address.is_unicast_link_local()
            || address.is_multicast()
            || address.is_unspecified())
    };
    match address {
        IpAddr::V4(address) => is_v4(address),
        IpAddr::V6(address) => is_v6(address),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shoherd_core::{Harness, model_hosts};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);

    impl Resolver for Fake {
        fn addresses(&self, host: &str) -> Vec<IpAddr> {
            self.0.lock().unwrap().push(host.into());
            match host {
                "api.anthropic.com" | "mcp-proxy.anthropic.com" => {
                    vec![IpAddr::from([203, 0, 113, 1])]
                }
                "mcp.example.com" | "two.example.com" => vec![IpAddr::from([203, 0, 113, 2])],
                _ => Vec::new(),
            }
        }

        fn name(&self, address: IpAddr) -> Option<String> {
            self.0.lock().unwrap().push(address.to_string());
            let name = match address.to_string().as_str() {
                "203.0.113.2" => "two.example.com",
                "203.0.113.3" => "api.anthropic.com",
                _ => return None,
            };
            Some(name.into())
        }
    }

    /// 名前を聞かない相手は、IP アドレスのまま見える。
    #[test]
    fn every_model_host_is_asked() {
        use Harness::{Agy, ClaudeCode, Codex, Grok, OpenCode};
        for harness in [ClaudeCode, Codex, Agy, Grok, OpenCode] {
            for host in model_hosts(harness) {
                assert!(COMMON.contains(host), "{host}");
            }
        }
    }

    fn asked(names: &Arc<Names>, fake: &Fake, addresses: &[&str], now: Millis) -> Vec<String> {
        asked_with(names, fake, addresses, &[], now)
    }

    fn asked_with(
        names: &Arc<Names>,
        fake: &Fake,
        addresses: &[&str],
        hosts: &[String],
        now: Millis,
    ) -> Vec<String> {
        fake.0.lock().unwrap().clear();
        let addresses = addresses.iter().map(|address| (*address).to_owned());
        names.ask(names.unknown(addresses.collect(), now), hosts, now);
        let limit = Instant::now() + Duration::from_secs(5);
        while lock(&names.book).is_asking && Instant::now() < limit {
            thread::sleep(Duration::from_millis(5));
        }
        fake.0.lock().unwrap().clone()
    }

    #[test]
    fn an_unknown_address_is_asked_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("names.json");
        let fake = Arc::new(Fake::default());
        let names = Arc::new(Names::open(path.clone(), fake.clone()));
        let addresses = ["203.0.113.1", "203.0.113.2", "203.0.113.3", "192.168.1.1"];
        let first = asked(&names, &fake, &addresses, 0);
        // 名前から分かったものは聞かない。引いた名前は、同じ IP アドレスになるかを確かめる。
        let mut rest = first[COMMON.len()..].to_vec();
        rest.sort();
        let expected = [
            "203.0.113.2",
            "203.0.113.3",
            "api.anthropic.com",
            "two.example.com",
        ];
        assert_eq!(rest, expected);
        assert_eq!(names.version(), 1);

        let all = Names::open(path, fake.clone()).all();
        let both = ["api.anthropic.com", "mcp-proxy.anthropic.com"];
        assert_eq!(all["203.0.113.1"], both);
        assert_eq!(all["203.0.113.2"], ["two.example.com"]);
        assert_eq!(all.len(), 2);

        assert!(asked(&names, &fake, &addresses, 1000).is_empty());
        assert_eq!(
            asked(&names, &fake, &["203.0.113.4"], 1000),
            ["203.0.113.4"]
        );
        let later = asked(&names, &fake, &["203.0.113.3"], RETRY + 1);
        assert_eq!(later.len(), COMMON.len() + 2);
    }

    #[test]
    fn a_name_learned_later_replaces_the_guess() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let names = Arc::new(Names::open(dir.path().join("names.json"), fake.clone()));
        asked(&names, &fake, &["203.0.113.2"], 0);
        assert_eq!(names.all()["203.0.113.2"], ["two.example.com"]);
        let hosts = ["mcp.example.com".to_owned()];
        let ask = |now| asked_with(&names, &fake, &["203.0.113.2"], &hosts, now);
        assert_eq!(ask(1000), hosts);
        assert_eq!(names.all()["203.0.113.2"], hosts);
        assert!(ask(2000).is_empty());
        // 答えの IP アドレスは入れ替わるので、知らない相手が現れたら、もう一度試す。
        let ask = |now| asked_with(&names, &fake, &["203.0.113.9"], &hosts, now);
        assert_eq!(
            ask(AGAIN + 2000)[COMMON.len()..],
            ["mcp.example.com", "203.0.113.9"]
        );
    }
}
