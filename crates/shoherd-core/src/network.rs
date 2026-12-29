//! 会話ログに残る外とのやりとりと、測った通信を突き合わせて、1往復ずつの一覧にする。
//!
//! 通信は暗号化されているので、何の通信かは、始まった時刻、相手、動かしたプロセスから決める。
//! どれにも当てはまらない通信は、推測せずに「その他」にする。

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::traffic::{Kin, Route, Series, Trip};
use crate::{Harness, Millis, mask};

/// 測った時刻は、始まりから最大で1秒遅れる。ログの時刻も、書くときに少しずれる。
const EARLY: Millis = 500;
const LATE: Millis = 4_000;
/// やりとりが終わった後に、測った時刻が遅れて届く長さ。
const TAIL: Millis = 1_500;
/// モデルへの依頼は、いつもこれより大きい。
const ASKS: u64 = 1_000;
/// 応答がこれより小さければ、利用状況を送っただけとみなす。モデルの相手に送るものもある。
const ANSWER: u64 = 1_000;
/// コマンドの始まりと、そのプロセスの始まりのずれ。
const LAUNCH: Millis = 3_000;
/// 最後の通信からこれだけの間は、まだ続いているとみなす。
const LIVE: Millis = 3_000;
/// 画面に渡すコマンドの長さの上限（文字数）
const MAX_COMMAND: usize = 500;

/// 利用状況を送る先。
const TELEMETRY: [&str; 6] = [
    "datadoghq.com",
    "api.mixpanel.com",
    "ab.chatgpt.com",
    "play.googleapis.com",
    "sentry.io",
    "statsigapi.net",
];

/// Claude のアカウントにつないだサーバーの、名前の始まりと、その相手。
const CONNECTOR: (&str, &str) = ("claude_ai_", "mcp-proxy.anthropic.com");
/// 設定に書かれない、Claude Code が自分でつなぐサーバーと、その相手。
const BROWSER: (&str, &str) = ("claude-in-chrome", "bridge.claudeusercontent.com");
/// 同じ相手との小さな通信が続いているとき、1行にまとめる長さと、1回の大きさ。
const POLL: Millis = 10 * 60_000;
const TINY: u64 = 2_000;

/// ハーネスがモデルに依頼する相手。よく使う順
pub fn model_hosts(harness: Harness) -> &'static [&'static str] {
    match harness {
        Harness::ClaudeCode => &["api.anthropic.com"],
        Harness::Codex => &["chatgpt.com", "api.openai.com"],
        Harness::Agy => &[
            "cloudcode-pa.googleapis.com",
            "daily-cloudcode-pa.googleapis.com",
            "generativelanguage.googleapis.com",
        ],
        Harness::Grok => &["cli-chat-proxy.grok.com", "api.x.ai"],
        // 利用者が選んだ会社のモデルに、直接依頼する。
        Harness::OpenCode => &[
            "opencode.ai",
            "api.anthropic.com",
            "chatgpt.com",
            "api.openai.com",
            "openrouter.ai",
            "generativelanguage.googleapis.com",
            "api.x.ai",
            "api.githubcopilot.com",
        ],
    }
}

/// そのハーネスの会社のモデルか。ほかのモデルは、別の相手に依頼する。
fn is_own_model(harness: Harness, model: Option<&str>) -> bool {
    // OpenCode は、どの会社のモデルにも依頼する。
    harness != Harness::OpenCode
        && model.is_none_or(|model| match harness {
            Harness::ClaudeCode => model.starts_with("claude"),
            Harness::Codex => !model.contains("oss") && !model.contains([':', '/']),
            Harness::Agy | Harness::Grok | Harness::OpenCode => true,
        })
}

/// 会話ログに残っている、外とのやりとり。
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// 会話の中で重ならない名前
    pub id: String,
    pub started_at: Millis,
    /// まだ終わっていなければ `None`
    pub ended_at: Option<Millis>,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    Model(ModelCall),
    Mcp {
        server: String,
        tool: String,
    },
    Web {
        /// 検索なら `true`、ページを読むなら `false`
        search: bool,
        /// 検索の言葉か、URL
        target: String,
        /// HTTP の状態
        status: Option<u16>,
    },
    Command {
        command: String,
    },
    Other {
        process: String,
        /// 利用状況の送信
        telemetry: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCall {
    pub model: Option<String>,
    /// 送ったトークンの数。`cached` を含む
    pub input: Option<u64>,
    pub cached: Option<u64>,
    pub output: Option<u64>,
    pub request_id: Option<String>,
    pub failure: Option<Failure>,
}

/// モデルから応答をもらえなかった理由。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    /// HTTP の状態
    pub status: Option<u16>,
    /// `ECONNRESET` など
    pub code: Option<String>,
    /// 何回目の再試行につながったか
    pub attempt: Option<u32>,
}

/// 通信の種類。画面の絞り込みに使う
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActionKind {
    Model,
    Mcp,
    Web,
    Command,
    Other,
}

impl ActionKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Mcp => "mcp",
            Self::Web => "web",
            Self::Command => "command",
            Self::Other => "other",
        }
    }
}

impl Action {
    pub fn kind(&self) -> ActionKind {
        match self {
            Self::Model(_) => ActionKind::Model,
            Self::Mcp { .. } => ActionKind::Mcp,
            Self::Web { .. } => ActionKind::Web,
            Self::Command { .. } => ActionKind::Command,
            Self::Other { .. } => ActionKind::Other,
        }
    }

    /// 画面に出す、MCP のサーバーの名前。
    fn server_name(server: &str) -> &str {
        if let Some(name) = server.strip_prefix(CONNECTOR.0) {
            return name;
        }
        // `plugin_プラグイン_サーバー` の形。プラグインの名前にも `_` が入ることがある。
        let Some(name) = server.strip_prefix("plugin_") else {
            return server;
        };
        let half = name.len() / 2;
        match (name.get(..half), name.get(half + 1..)) {
            (Some(plugin), Some(server)) if plugin == server => server,
            _ => name.split_once('_').map_or(name, |(_, server)| server),
        }
    }

    pub fn has_failed(&self) -> bool {
        match self {
            Self::Model(call) => call.failure.is_some(),
            Self::Web { status, .. } => status.is_some_and(|status| status >= 400),
            _ => false,
        }
    }

    /// 秘密情報を伏せ、画面に出す長さにする。
    fn cleaned(self) -> Self {
        match self {
            Self::Web {
                search,
                target,
                status,
            } => Self::Web {
                target: if search {
                    mask(&target)
                } else {
                    mask(without_query(&target))
                },
                search,
                status,
            },
            Self::Command { command } => {
                let masked = mask(&command);
                let command = match masked.char_indices().nth(MAX_COMMAND) {
                    Some((end, _)) => format!("{}…", &masked[..end]),
                    None => masked,
                };
                Self::Command { command }
            }
            Self::Mcp { server, tool } => Self::Mcp {
                server: Self::server_name(&server).to_owned(),
                tool,
            },
            other => other,
        }
    }
}

impl Call {
    /// 依頼を送ったのが測った値に現れる、最も遅い時刻。
    fn sent_by(&self) -> Millis {
        let late = self.started_at + LATE;
        self.ended_at.map_or(late, |end| late.min(end + TAIL))
    }

    /// `trip` のときに動いていて、文にそのプロセスの名前があるコマンドか。
    pub fn ran(&self, trip: &Trip, now: Millis) -> bool {
        let Action::Command { command } = &self.action else {
            return false;
        };
        let end = self.ended_at.unwrap_or(now) + TAIL;
        let was_running = self.started_at - EARLY <= trip.started_at && trip.started_at <= end;
        let name = trip.kin.first().map(|kin| kin.name.as_str());
        was_running && name.is_some_and(|name| mentions(command, name))
    }
}

/// 一覧の1行。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exchange {
    pub id: String,
    pub at: Millis,
    pub duration: Option<Millis>,
    pub live: bool,
    pub host: Option<String>,
    pub action: Action,
    pub failed: bool,
    /// 測っていなければ `None`
    pub measured: Option<Measured>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    /// まとめた往復の数
    pub trips: usize,
    pub sent: u64,
    pub received: u64,
    pub resent: u64,
    pub rtt: Option<f32>,
    /// 相手の IP アドレスとポート。通信の多い順
    pub remotes: Vec<String>,
    pub local: Option<String>,
    pub interface: String,
    pub protocol: String,
    pub kin: Vec<Kin>,
    /// 1つのプロセスで動くいくつもの会話のうち、どれのものか分からない
    pub shared: bool,
    pub series: Series,
}

/// 突き合わせる材料。
pub struct Material<'a> {
    pub harness: Harness,
    pub calls: Vec<Call>,
    /// 同じプロセスで動く、ほかの会話のやりとり
    pub rivals: Vec<Call>,
    pub trips: Vec<Trip>,
    /// IP アドレスの名前の候補。確からしい順
    pub names: &'a HashMap<String, Vec<String>>,
    /// MCP のサーバーの名前と、その相手
    pub servers: &'a HashMap<String, String>,
    pub now: Millis,
}

/// 新しい順の一覧にする。
pub fn exchanges(material: Material) -> Vec<Exchange> {
    let own = material.calls.into_iter().map(|call| (call, true));
    let rivals = material.rivals.into_iter().map(|call| (call, false));
    let mut calls: Vec<_> = own.chain(rivals).collect();
    calls.sort_by_key(|(call, _)| call.started_at);
    let (calls, is_own): (Vec<_>, Vec<_>) = calls.into_iter().unzip();
    let model_hosts = model_hosts(material.harness);
    let talking = Talking::of(material.harness);
    let mut trips = material.trips;
    if let Some(talking) = &talking {
        trips = talking.divided(trips, &calls, |trip| {
            let names = names_of(material.names, trip);
            is_direct(trip)
                && names
                    .iter()
                    .any(|name| model_hosts.contains(&name.as_str()))
        });
    }
    trips.sort_by_key(|trip| trip.started_at);
    let mut matcher = Matcher {
        owners: vec![None; trips.len()],
        calls: &calls,
        is_own: &is_own,
        trips: &trips,
        names: material.names,
        harness: material.harness,
        model_hosts,
        talking,
        servers: material.servers,
        now: material.now,
    };
    matcher.models();
    matcher.tools();
    matcher.commands();
    let mut rows = matcher.rows();
    rows.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
    rows
}

/// 1つの接続で続けて依頼するハーネスの癖。
struct Talking {
    /// 1つの会話の依頼を、いつも同じ接続でするか。
    ///
    /// 同じ相手に、利用状況なども別の接続で送るので、量と近さだけでは依頼を見分けられない。
    keeps_line: bool,
    /// 依頼は、これより大きい。
    least: u64,
    /// ログの時刻が、送った時刻より遅れる長さ
    early: Millis,
    /// 検索も、同じ接続でするか
    searches: bool,
    /// 応答は、いつも依頼より大きいか
    replies_more: bool,
}

impl Talking {
    fn of(harness: Harness) -> Option<Self> {
        match harness {
            // 2回目からの依頼は、増えた分だけを送るので小さい。
            Harness::Codex => Some(Self {
                keeps_line: true,
                least: 100,
                early: EARLY,
                searches: false,
                replies_more: false,
            }),
            // ログの時刻は、秒より下が切り捨てられている。
            Harness::Agy => Some(Self {
                keeps_line: true,
                least: ASKS,
                early: 0,
                searches: true,
                replies_more: false,
            }),
            // 会話の記録を送る別の接続も、依頼と同じくらい大きい。そちらは、ほとんど受け取らない。
            Harness::Grok => Some(Self {
                keeps_line: true,
                least: ASKS,
                early: EARLY,
                searches: false,
                replies_more: true,
            }),
            // 会話の途中でも接続を替える。
            Harness::OpenCode => Some(Self {
                keeps_line: false,
                least: ASKS,
                early: EARLY,
                searches: false,
                replies_more: false,
            }),
            Harness::ClaudeCode => None,
        }
    }

    /// 続けてした依頼が1つの往復に見えているところを、ログの時刻に合わせて分ける。
    fn divided(
        &self,
        trips: Vec<Trip>,
        calls: &[Call],
        is_talk: impl Fn(&Trip) -> bool,
    ) -> Vec<Trip> {
        let is_ask = |call: &&Call| match call.action {
            Action::Model(_) => true,
            Action::Web { search, .. } => search && self.searches,
            _ => false,
        };
        let asks: Vec<&Call> = calls.iter().filter(is_ask).collect();
        let mut found = Vec::with_capacity(trips.len());
        for mut trip in trips {
            if trip.series.step == 1 && is_talk(&trip) {
                let start = asks.partition_point(|ask| ask.started_at + LATE < trip.started_at);
                let end = asks.partition_point(|ask| ask.started_at <= trip.ended_at);
                for ask in &asks[start..end.max(start)] {
                    let during = ask.started_at - self.early..=ask.sent_by();
                    let seconds = (trip.started_at..).step_by(1000);
                    let mut later = seconds.zip(&trip.series.values).skip(1);
                    let sends = later
                        .position(|(at, (sent, _))| *sent >= self.least && during.contains(&at));
                    if let Some(index) = sends {
                        let rest = trip.split_off(index + 1);
                        found.push(std::mem::replace(&mut trip, rest));
                    }
                }
            }
            found.push(trip);
        }
        found
    }
}

fn names_of<'a>(names: &'a HashMap<String, Vec<String>>, trip: &Trip) -> &'a [String] {
    let route = trip.route.as_ref();
    let names = route.and_then(|route| names.get(&route.address));
    names.map(Vec::as_slice).unwrap_or_default()
}

/// ハーネスが自分で通信したか。
fn is_direct(trip: &Trip) -> bool {
    trip.kin.len() <= 1
}

struct Matcher<'a> {
    /// 測った通信ごとの、当てはまるやりとりの番号
    owners: Vec<Option<usize>>,
    calls: &'a [Call],
    /// 一覧にする会話のものか
    is_own: &'a [bool],
    trips: &'a [Trip],
    names: &'a HashMap<String, Vec<String>>,
    harness: Harness,
    model_hosts: &'static [&'static str],
    talking: Option<Talking>,
    servers: &'a HashMap<String, String>,
    now: Millis,
}

impl<'a> Matcher<'a> {
    fn names_of(&self, trip: &Trip) -> &'a [String] {
        names_of(self.names, trip)
    }

    fn is_model(&self, names: &[String]) -> bool {
        let mut names = names.iter();
        names.any(|name| self.model_hosts.contains(&name.as_str()))
    }

    /// ハーネスが、裏の処理のために自分をもう1つ動かしたものか。コマンドが動かしたものではない。
    fn is_twin(trip: &Trip) -> bool {
        let harness = trip.kin.last().map(|kin| &kin.name);
        trip.kin.iter().all(|kin| Some(&kin.name) == harness)
    }

    /// そのやりとりの通信かもしれないか。ほかの会話のものは、どちらのものか分からない通信だけを取る。
    fn may_take(&self, number: usize, trip: &Trip) -> bool {
        self.is_own[number] || trip.owners.len() > 1
    }

    fn host_of_server(&self, server: &str) -> Option<&'a str> {
        if server == BROWSER.0 {
            return Some(BROWSER.1);
        }
        let known = self.servers.get(server).map(String::as_str);
        known.or_else(|| server.starts_with(CONNECTOR.0).then_some(CONNECTOR.1))
    }

    fn end(&self, call: &Call) -> Millis {
        call.ended_at.unwrap_or(self.now)
    }

    /// まだ何にも当てはまっていない通信のうち、`number` のやりとりのもので、`from` から `to` に始まったもの。
    fn free(
        &self,
        number: usize,
        from: Millis,
        to: Millis,
    ) -> impl Iterator<Item = (usize, &'a Trip)> {
        let start = self.trips.partition_point(|trip| trip.started_at < from);
        let trips = (start..).zip(&self.trips[start..]);
        trips
            .take_while(move |(_, trip)| trip.started_at <= to)
            .filter(move |(index, trip)| {
                self.owners[*index].is_none() && self.may_take(number, trip)
            })
    }

    /// 始まりが最も近いもの。
    fn nearest(&self, number: usize, to: Millis, accepts: impl Fn(&Trip) -> bool) -> Option<usize> {
        let started_at = self.calls[number].started_at;
        let near = self.free(number, started_at - EARLY, to);
        near.filter(|(_, trip)| accepts(trip))
            .min_by_key(|(_, trip)| (trip.started_at - started_at).abs())
            .map(|(index, _)| index)
    }

    /// `number` の依頼を送った通信かもしれないもの。
    fn requests(&self, number: usize) -> impl Iterator<Item = (usize, &'a Trip)> {
        let call = &self.calls[number];
        let talking = self.talking.as_ref();
        let (early, least) = talking.map_or((EARLY, ASKS), |one| (one.early, one.least));
        self.free(number, call.started_at - early, call.sent_by())
            .filter(move |(_, trip)| {
                let names = self.names_of(trip);
                // 名前を引けないときや、別の相手に頼む設定のときは、大きさだけで決める。
                let is_enough = match names.is_empty() {
                    true => trip.route.is_some() && trip.sent >= ASKS,
                    false => self.is_model(names) && trip.sent >= least,
                };
                is_direct(trip) && is_enough
            })
    }

    fn numbers(&self, accepts: impl Fn(&Action) -> bool) -> Vec<usize> {
        let calls = (0..).zip(self.calls);
        let calls = calls.filter(|(_, call)| accepts(&call.action));
        calls.map(|(number, _)| number).collect()
    }

    /// 応答を受け取り終えたはずか。
    fn is_answered(call: &Call) -> bool {
        call.ended_at.is_some() && !call.action.has_failed()
    }

    /// 会話に使っている接続と、それで依頼した回数と、最も大きな依頼。
    fn talks(&self, asked: &[usize]) -> HashMap<Line<'a>, (usize, u64)> {
        let mut talks: HashMap<Line, (usize, u64)> = HashMap::new();
        let replies_more = self.talking.as_ref().is_some_and(|one| one.replies_more);
        for number in asked {
            let is_answered = Self::is_answered(&self.calls[*number]);
            let mut lines = HashMap::new();
            for (_, trip) in self.requests(*number) {
                let least = if replies_more { trip.sent } else { ANSWER };
                if trip.received >= least || (!is_answered && trip.sent >= ASKS) {
                    let largest: &mut u64 = lines.entry(line(trip)).or_default();
                    *largest = trip.sent.max(*largest);
                }
            }
            for (line, sent) in lines {
                let (times, largest) = talks.entry(line).or_default();
                *times += 1;
                *largest = sent.max(*largest);
            }
        }
        talks
    }

    fn models(&mut self) {
        let asked = self.numbers(|action| matches!(action, Action::Model(_)));
        if self.talking.as_ref().is_some_and(|one| one.keeps_line) {
            self.talk(&asked);
        } else {
            for &number in &asked {
                let call = &self.calls[number];
                let best = self.requests(number).min_by_key(|(_, trip)| {
                    (
                        self.names_of(trip).is_empty(),
                        // 終わった後に始まったのは、すぐ次にした依頼かもしれない。
                        trip.started_at > self.end(call),
                        Self::is_answered(call) && trip.received < ANSWER,
                        (trip.started_at - call.started_at).abs(),
                        Reverse(trip.sent),
                    )
                });
                if let Some((index, _)) = best {
                    self.owners[index] = Some(number);
                }
            }
        }
        self.follow();
        self.join_closed(&asked);
    }

    /// 応答を受け取ってすぐに閉じた接続の、残りの受信。どの接続のものかは記録に残らない。
    fn join_closed(&mut self, asked: &[usize]) {
        let mut silent: HashMap<usize, &Trip> = HashMap::new();
        let mut heard = HashSet::new();
        for (trip, owner) in self.trips.iter().zip(&self.owners) {
            let Some(number) = *owner else { continue };
            if trip.received > 0 {
                heard.insert(number);
            } else {
                silent.entry(number).or_insert(trip);
            }
        }
        for number in asked {
            let Some(asking) = silent.get(number).filter(|_| !heard.contains(number)) else {
                continue;
            };
            let until = self.end(&self.calls[*number]) + TAIL;
            let rest = self
                .free(*number, asking.started_at, until)
                .find(|(_, trip)| {
                    trip.route.is_none()
                        && is_direct(trip)
                        && pid(trip) == pid(asking)
                        && trip.received > trip.sent
                });
            if let Some((index, _)) = rest {
                self.owners[index] = Some(*number);
            }
        }
    }

    /// 1つの接続で続けてした依頼。
    fn talk(&mut self, asked: &[usize]) {
        let talks = self.talks(asked);
        for number in asked {
            let started_at = self.calls[*number].started_at;
            let known = self.requests(*number).filter_map(|(index, trip)| {
                let talk = talks.get(&line(trip))?;
                let gap = (trip.started_at - started_at).abs();
                Some((Reverse(*talk), gap, index))
            });
            if let Some((_, _, index)) = known.min() {
                self.owners[index] = Some(*number);
            }
        }
        if self.talking.as_ref().is_some_and(|one| one.searches) {
            for number in self.numbers(|one| matches!(one, Action::Web { search: true, .. })) {
                if let Some(index) = self.search(number, &talks) {
                    self.owners[index] = Some(number);
                }
            }
        }
    }

    /// 会話に使っている接続でした検索。
    fn search(&self, number: usize, talks: &HashMap<Line<'a>, (usize, u64)>) -> Option<usize> {
        let call = &self.calls[number];
        self.free(number, call.started_at, self.end(call) + TAIL)
            .find(|(_, trip)| trip.sent >= ASKS && talks.contains_key(&line(trip)))
            .map(|(index, _)| index)
    }

    /// 応答の続きを、依頼と同じやりとりにする。
    fn follow(&mut self) {
        // 応答が長く途切れると、続きが別の往復に見える。
        for index in 0..self.trips.len() {
            let Some(number) = self.owners[index] else {
                continue;
            };
            let first = &self.trips[index];
            let until = self.end(&self.calls[number]) + TAIL;
            let is_same = |trip: &Trip| line(trip) == line(first);
            let rest: Vec<_> = self
                .free(number, first.started_at, until)
                .filter(|(_, trip)| is_same(trip))
                .map(|(index, _)| index)
                .collect();
            for index in rest {
                self.owners[index] = Some(number);
            }
        }
    }

    /// MCP と Web。
    fn tools(&mut self) {
        // モデルと同じ IP アドレスを使う相手
        let crowded: HashSet<&str> = self
            .names
            .values()
            .filter(|names| self.is_model(names))
            .flatten()
            .map(String::as_str)
            .collect();
        let mut pairs = Vec::new();
        for (number, call) in self.calls.iter().enumerate() {
            let Some(host) = self.host_of_tool(&call.action) else {
                continue;
            };
            let to = self.end(call) + TAIL;
            let is_host = |trip: &Trip| self.names_of(trip).iter().any(|name| name == host);
            if crowded.contains(host) {
                // モデルと同じ IP アドレスなので、始まりが最も近い1つだけにする。
                let near = self.nearest(number, to, |trip| is_direct(trip) && is_host(trip));
                if let Some(index) = near {
                    self.owners[index] = Some(number);
                }
            } else {
                let named = self.free(number, call.started_at - EARLY, to);
                let named = named.filter(|(_, trip)| is_host(trip));
                pairs.extend(named.map(|(index, _)| (index, number)));
            }
        }
        self.share(pairs);
        let served: HashSet<usize> = self.owners.iter().flatten().copied().collect();
        for number in self.numbers(|action| matches!(action, Action::Web { search: false, .. })) {
            if !served.contains(&number)
                && let Some(index) = self.page(number, self.end(&self.calls[number]) + TAIL)
            {
                self.owners[index] = Some(number);
            }
        }
    }

    /// MCP と Web の相手の名前。
    fn host_of_tool(&self, action: &'a Action) -> Option<&'a str> {
        match action {
            Action::Mcp { server, .. } => self.host_of_server(server),
            // Codex の検索は、見る間に終わる接続で行うので、どれのことか分からない。
            // Grok の検索は、どの接続でするかを確かめられていない。
            // OpenCode の検索は、モデルとは別の会社に頼む。
            Action::Web { search: true, .. } if self.talking.is_some() => None,
            Action::Web { search: true, .. } => self.model_hosts.first().copied(),
            Action::Web { target, .. } => host_of(target),
            _ => None,
        }
    }

    /// 相手が合う通信を分ける。`pairs` は、通信と、その間に動いていたやりとりの番号。
    ///
    /// 同じ相手に重ねて頼んだときに、1つがすべてを取らないよう、まず1つずつ渡す。
    fn share(&mut self, mut pairs: Vec<(usize, usize)>) {
        pairs.sort_unstable();
        let mut lines: HashSet<(usize, Line)> = HashSet::new();
        let mut served = HashSet::new();
        // 始まりは1秒ごとにしか分からないので、終わりも合うものを先に決める。
        for is_strict in [true, false] {
            for &(index, number) in &pairs {
                if self.owners[index].is_none()
                    && !served.contains(&number)
                    && (!is_strict || self.ends_with(index, number))
                {
                    self.owners[index] = Some(number);
                    served.insert(number);
                    lines.insert((number, line(&self.trips[index])));
                }
            }
        }
        pairs.retain(|(index, _)| self.owners[*index].is_none());
        for rivals in pairs.chunk_by(|a, b| a.0 == b.0) {
            let best = rivals.iter().min_by_key(|(index, number)| {
                let trip = &self.trips[*index];
                (
                    !lines.contains(&(*number, line(trip))),
                    !self.ends_with(*index, *number),
                    (trip.started_at - self.calls[*number].started_at).abs(),
                )
            });
            if let Some(&(index, number)) = best {
                self.owners[index] = Some(number);
            }
        }
    }

    /// 通信とやりとりが、同じころに終わったか。
    fn ends_with(&self, index: usize, number: usize) -> bool {
        (self.trips[index].ended_at - self.end(&self.calls[number])).abs() <= TAIL
    }

    /// ページを読んだ通信。別の名前の相手に移ることも、モデルの相手に読ませることもある。
    fn page(&self, number: usize, to: Millis) -> Option<usize> {
        let is_stranger = |trip: &Trip| {
            let is_known = |name: &String| {
                self.model_hosts.contains(&name.as_str())
                    || is_telemetry(name)
                    || self.servers.values().any(|host| host == name)
            };
            is_direct(trip) && !self.names_of(trip).iter().any(is_known)
        };
        let is_model = |trip: &Trip| is_direct(trip) && self.is_model(self.names_of(trip));
        let stranger = self.nearest(number, to, is_stranger);
        stranger.or_else(|| self.nearest(number, to, is_model))
    }

    /// 子のプロセスの通信。
    fn commands(&mut self) {
        for (index, trip) in self.trips.iter().enumerate() {
            if self.owners[index].is_none() && !Self::is_twin(trip) {
                let found = self.launched(trip).or_else(|| self.running(trip));
                self.owners[index] = found.or_else(|| self.served(trip));
            }
        }
    }

    /// 始まりが、`trip` のプロセスか、その親の始まりと合うコマンド。
    fn launched(&self, trip: &Trip) -> Option<usize> {
        let started: Vec<_> = trip.kin[..trip.kin.len() - 1]
            .iter()
            .filter_map(|kin| kin.started_at)
            .collect();
        let earliest = *started.iter().min()?;
        let latest = *started.iter().max()?;
        let near = self.between(earliest - LAUNCH, latest + LAUNCH);
        // Codex のログには、コマンドを動かした時刻がある。その前に始まったのは、MCP のサーバーなど。
        let early = if self.harness == Harness::Codex {
            EARLY
        } else {
            LAUNCH
        };
        let gap = |call: &Call| {
            let gaps = started.iter().map(|at| at - call.started_at);
            let gaps = gaps.filter(|gap| *gap >= -early).map(Millis::abs);
            gaps.min().unwrap_or(Millis::MAX)
        };
        near.filter(|(number, _)| self.may_take(*number, trip))
            .filter(|(_, call)| matches!(call.action, Action::Command { .. }))
            .map(|(number, call)| (gap(call), number))
            .filter(|(gap, _)| *gap <= LAUNCH)
            .min()
            .map(|(_, number)| number)
    }

    /// そのとき動いていて、文にプロセスの名前があるコマンド。
    fn running(&self, trip: &Trip) -> Option<usize> {
        let calls = self.between(Millis::MIN, trip.started_at + EARLY);
        calls
            .rev()
            .find(|(number, call)| self.may_take(*number, trip) && call.ran(trip, self.now))
            .map(|(number, _)| number)
    }

    /// そのとき使っていた MCP。サーバーを子のプロセスで動かしているもの
    fn served(&self, trip: &Trip) -> Option<usize> {
        let calls = self.between(Millis::MIN, trip.started_at + EARLY);
        let is_serving = |call: &Call| {
            matches!(&call.action, Action::Mcp { server, .. } if self.host_of_server(server).is_none())
                && self.end(call) + TAIL >= trip.started_at
        };
        calls
            .rev()
            .take(50)
            .find(|(number, call)| self.may_take(*number, trip) && is_serving(call))
            .map(|(number, _)| number)
    }

    fn between(
        &self,
        from: Millis,
        to: Millis,
    ) -> impl DoubleEndedIterator<Item = (usize, &'a Call)> {
        let start = self.calls.partition_point(|call| call.started_at < from);
        let end = self.calls.partition_point(|call| call.started_at <= to);
        let end = end.max(start);
        (start..end).zip(&self.calls[start..end])
    }

    fn rows(&self) -> Vec<Exchange> {
        let mut found: HashMap<usize, Vec<&Trip>> = HashMap::new();
        let mut others = Vec::new();
        for (index, trip) in self.trips.iter().enumerate() {
            match self.owners[index] {
                Some(number) => found.entry(number).or_default().push(trip),
                None => others.push(trip),
            }
        }
        let others = self.gathered(others);
        let mut rows: Vec<_> = others.iter().map(|trips| self.other(trips)).collect();
        for (number, call) in self.calls.iter().enumerate() {
            let trips = found.remove(&number).unwrap_or_default();
            if self.is_own[number] {
                rows.extend(self.row(call, &trips));
            }
        }
        rows
    }

    fn row(&self, call: &Call, trips: &[&Trip]) -> Option<Exchange> {
        let host = self.host(call, trips);
        // ログだけでは、ネットワークを使ったか分からないもの。
        let is_known = match &call.action {
            Action::Model(_) | Action::Web { .. } => true,
            Action::Mcp { .. } => host.is_some(),
            Action::Command { command } => uses_network(command),
            Action::Other { .. } => false,
        };
        if trips.is_empty() && !is_known {
            return None;
        }
        let first = trips.iter().map(|trip| trip.started_at).min();
        let last = trips.iter().map(|trip| trip.ended_at).max();
        let is_command = matches!(call.action, Action::Command { .. });
        let (at, duration) = if is_command {
            let span = first.zip(last).map(|(first, last)| last - first);
            (first.unwrap_or(call.started_at), span)
        } else {
            let ended_at = call.ended_at;
            (
                call.started_at,
                ended_at.map(|end| (end - call.started_at).max(0)),
            )
        };
        let is_active = last.is_some_and(|last| self.now - last < LIVE);
        Some(Exchange {
            id: call.id.clone(),
            at,
            duration,
            live: if is_command {
                is_active
            } else {
                call.ended_at.is_none()
            },
            host,
            failed: call.action.has_failed(),
            action: call.action.clone().cleaned(),
            measured: self.measured(trips),
        })
    }

    /// 数秒おきの確認のような、同じ相手との小さな通信を、1つにまとめる。
    fn gathered(&self, trips: Vec<&'a Trip>) -> Vec<Vec<&'a Trip>> {
        let mut groups: Vec<Vec<&Trip>> = Vec::new();
        let mut last: HashMap<(u32, &str, bool), usize> = HashMap::new();
        for trip in trips {
            let address = trip.route.as_ref().map(|route| route.address.as_str());
            let name = self.names_of(trip).first().map(String::as_str);
            let key = (
                pid(trip),
                name.or(address).unwrap_or_default(),
                trip.owners.len() > 1,
            );
            let is_tiny = trip.sent + trip.received < TINY;
            let group = last.get(&key).filter(|_| is_tiny);
            let group = group.map(|index| &mut groups[*index]);
            match group.filter(|group| trip.started_at - group[0].started_at < POLL) {
                Some(group) => group.push(trip),
                None => {
                    if is_tiny {
                        last.insert(key, groups.len());
                    }
                    groups.push(vec![trip]);
                }
            }
        }
        groups
    }

    fn other(&self, trips: &[&Trip]) -> Exchange {
        let trip = trips[0];
        let ended_at = trips.iter().map(|trip| trip.ended_at).max();
        let ended_at = ended_at.unwrap_or(trip.ended_at);
        let route = trip.route.as_ref();
        let names = self.names_of(trip);
        let host = names.first().cloned();
        let local = route.map(|route| route.local.as_str()).unwrap_or_default();
        Exchange {
            id: format!("{}:{local}:{}", pid(trip), trip.started_at),
            at: trip.started_at,
            duration: Some(ended_at - trip.started_at),
            live: self.now - ended_at < LIVE,
            action: Action::Other {
                process: trip
                    .kin
                    .first()
                    .map(|kin| kin.name.clone())
                    .unwrap_or_default(),
                telemetry: names.iter().all(|name| is_telemetry(name)) && !names.is_empty(),
            },
            host: host.or_else(|| route.map(|route| route.address.clone())),
            failed: false,
            measured: self.measured(trips).map(|measured| Measured {
                shared: trip.owners.len() > 1,
                ..measured
            }),
        }
    }

    fn host(&self, call: &Call, trips: &[&Trip]) -> Option<String> {
        let heaviest = trips.iter().max_by_key(|trip| trip.sent + trip.received);
        let names = heaviest.map(|trip| self.names_of(trip)).unwrap_or_default();
        let name = names.first().cloned();
        let address = || Some(heaviest?.route.as_ref()?.address.clone());
        match &call.action {
            Action::Model(_) | Action::Web { search: true, .. } => {
                let is_model = |name: &&String| self.model_hosts.contains(&name.as_str());
                let default = || {
                    let model = match &call.action {
                        Action::Model(call) => call.model.as_deref(),
                        _ => None,
                    };
                    let host = self.model_hosts.first()?;
                    is_own_model(self.harness, model).then(|| (*host).to_owned())
                };
                let model = names.iter().find(is_model).cloned();
                model.or(name).or_else(address).or_else(default)
            }
            Action::Web { .. } if self.is_model(names) => name,
            Action::Web { target, .. } => host_of(target).map(str::to_owned).or(name),
            Action::Mcp { server, .. } => {
                let known = self.host_of_server(server).map(str::to_owned);
                known.or(name).or_else(address)
            }
            Action::Command { command } => {
                // すぐに終わったプロセスでは、接続が分からない。相手が文に1つだけあれば、それとみなす。
                let mut written: Vec<_> = hosts_in(command).collect();
                written.dedup();
                let written = (written.len() == 1).then(|| written[0].to_owned());
                let other = || {
                    trips
                        .iter()
                        .find_map(|trip| self.names_of(trip).first())
                        .cloned()
                };
                name.or(written).or_else(address).or_else(other)
            }
            Action::Other { .. } => name.or_else(address),
        }
    }

    fn measured(&self, trips: &[&Trip]) -> Option<Measured> {
        let (first, rest) = trips.split_first()?;
        let mut whole = (*first).clone();
        for trip in rest {
            whole.join(trip);
        }
        let mut amounts: Vec<(String, u64)> = Vec::new();
        for trip in trips {
            let Some(route) = &trip.route else { continue };
            let remote = if route.address.contains(':') {
                format!("[{}]:{}", route.address, route.port)
            } else {
                format!("{}:{}", route.address, route.port)
            };
            let amount = trip.sent + trip.received;
            match amounts.iter_mut().find(|(known, _)| *known == remote) {
                Some((_, sum)) => *sum += amount,
                None => amounts.push((remote, amount)),
            }
        }
        amounts.sort_by_key(|(_, amount)| std::cmp::Reverse(*amount));
        let route = whole.route.unwrap_or_default();
        Some(Measured {
            trips: trips.len(),
            sent: whole.sent,
            received: whole.received,
            resent: whole.resent,
            rtt: whole.rtt,
            remotes: amounts.into_iter().map(|(remote, _)| remote).collect(),
            local: Some(route.local).filter(|local| !local.is_empty()),
            interface: whole.interface,
            protocol: route.protocol,
            kin: whole.kin,
            shared: false,
            series: whole.series,
        })
    }
}

/// 接続と、それを使ったプロセス。
type Line<'a> = (u32, &'a Option<Route>);

fn line(trip: &Trip) -> Line<'_> {
    (pid(trip), &trip.route)
}

fn pid(trip: &Trip) -> u32 {
    trip.kin.first().map(|kin| kin.pid).unwrap_or_default()
}

fn is_telemetry(name: &str) -> bool {
    let is_under = |host: &&str| {
        let rest = name.strip_suffix(*host);
        rest.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    TELEMETRY.iter().any(is_under)
}

fn without_query(url: &str) -> &str {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    &url[..end]
}

/// URL の相手の名前。この PC の中だけのものは `None`
pub fn host_of(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let end = rest
        .find(|c: char| "/?#\"'`\\ ,;)<>|&".contains(c) || c.is_whitespace())
        .unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority.rsplit_once('@').map_or(authority, |(_, at)| at);
    let host = host.split(':').next().unwrap_or(host);
    let is_name = host.contains('.')
        && (host.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    let is_local = host.starts_with("127.") || host.ends_with(".local") || host == "0.0.0.0";
    (is_name && !is_local).then_some(host)
}

fn hosts_in(command: &str) -> impl Iterator<Item = &str> {
    let starts = ["https://", "http://", "ssh://", "wss://"];
    command.match_indices("://").filter_map(move |(at, _)| {
        let start = starts.iter().find_map(|scheme| {
            let from = (at + 3).checked_sub(scheme.len())?;
            command.get(from..at + 3).filter(|found| found == scheme)?;
            Some(from)
        })?;
        host_of(&command[start..])
    })
}

/// `name` が、1つの語として入っているか。
fn mentions(command: &str, name: &str) -> bool {
    // `git push` では、`git-remote-http` が通信する。`python3.12` のように、版が付くこともある。
    let name = name.split('-').next().unwrap_or(name);
    let is_version = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    let name = match name.split_once('.') {
        Some((stem, rest)) if is_version(rest) => stem,
        _ => name,
    };
    let is_part = |c: char| c.is_alphanumeric() || c == '_';
    !name.is_empty()
        && command
            .split(|c: char| !is_part(c))
            .any(|word| word == name)
}

/// 文だけから、ネットワークを使うと分かるコマンドか。
fn uses_network(command: &str) -> bool {
    let parts = command.split(['\n', ';', '|', '&', '(', '`']);
    parts.into_iter().any(|part| {
        let is_setting = |word: &&str| {
            word.contains('=') && !word.starts_with('-')
                || matches!(*word, "sudo" | "time" | "command" | "env" | "exec")
        };
        let mut words = part.split_whitespace().skip_while(is_setting);
        let program = words.next().unwrap_or_default();
        let program = program.rsplit('/').next().unwrap_or(program);
        let mut rest = words.filter(|word| !word.starts_with('-'));
        let mut verb = |verbs: &[&str]| rest.any(|word| verbs.contains(&word));
        match program {
            "curl" | "wget" => hosts_in(part).next().is_some(),
            "ssh" | "scp" | "sftp" => true,
            "gh" => verb(&["api", "pr", "issue", "repo", "run", "release", "search"]),
            "git" => verb(&["push", "pull", "fetch", "clone", "ls-remote"]),
            "npm" | "pnpm" | "yarn" | "bun" => {
                verb(&["install", "i", "add", "update", "publish", "view", "dlx"])
            }
            "npx" | "pnpx" | "bunx" | "uvx" => true,
            "pip" | "pip3" | "uv" | "brew" | "gem" | "go" | "flutter" | "dart" => {
                verb(&["install", "add", "get", "sync", "upgrade", "update"])
            }
            "cargo" => verb(&["install", "add", "update", "fetch", "publish", "search"]),
            "docker" => verb(&["pull", "push", "login"]),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = "203.0.113.1";
    const OTHER: &str = "203.0.113.9";

    fn call(
        id: &str,
        started_at: Millis,
        ended_at: impl Into<Option<Millis>>,
        action: Action,
    ) -> Call {
        Call {
            id: id.into(),
            started_at,
            ended_at: ended_at.into(),
            action,
        }
    }

    fn model() -> Action {
        Action::Model(ModelCall::default())
    }

    fn command(text: &str) -> Action {
        Action::Command {
            command: text.into(),
        }
    }

    fn mcp(server: &str) -> Action {
        Action::Mcp {
            server: server.into(),
            tool: "find".into(),
        }
    }

    fn kin(pid: u32, name: &str, started_at: Millis) -> Kin {
        Kin {
            pid,
            name: name.into(),
            started_at: Some(started_at),
        }
    }

    /// ハーネスが自分でした通信。
    fn trip(started_at: Millis, address: &str, sent: u64) -> Trip {
        Trip {
            started_at,
            ended_at: started_at + 1000,
            sent,
            received: 100,
            route: Some(Route {
                protocol: "tcp4".into(),
                local: "192.0.2.1:50000".into(),
                address: address.into(),
                port: "443".into(),
            }),
            kin: vec![kin(1, "claude", 0)],
            ..Trip::default()
        }
    }

    fn child(started_at: Millis, name: &str, launched_at: Millis) -> Trip {
        let mut child = trip(started_at, OTHER, 500);
        child.kin.insert(0, kin(7, name, launched_at));
        child
    }

    struct World {
        harness: Harness,
        names: HashMap<String, Vec<String>>,
        servers: HashMap<String, String>,
    }

    impl World {
        fn new(names: &[(&str, &[&str])], servers: &[(&str, &str)]) -> Self {
            let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
            let names = names.iter();
            let servers = servers.iter();
            Self {
                harness: Harness::ClaudeCode,
                names: names
                    .map(|(address, names)| ((*address).to_owned(), owned(names)))
                    .collect(),
                servers: servers
                    .map(|(name, host)| ((*name).to_owned(), (*host).to_owned()))
                    .collect(),
            }
        }

        fn rows(&self, calls: Vec<Call>, trips: Vec<Trip>) -> Vec<Exchange> {
            self.shared_rows(calls, Vec::new(), trips)
        }

        fn shared_rows(
            &self,
            calls: Vec<Call>,
            rivals: Vec<Call>,
            trips: Vec<Trip>,
        ) -> Vec<Exchange> {
            exchanges(Material {
                harness: self.harness,
                calls,
                rivals,
                trips,
                names: &self.names,
                servers: &self.servers,
                now: 100_000,
            })
        }
    }

    fn known() -> World {
        World::new(&[(MODEL, &["api.anthropic.com", "mcp.example.com"])], &[])
    }

    /// `(名前, 種類, 送信)`
    fn shown(rows: &[Exchange]) -> Vec<(&str, &'static str, Option<u64>)> {
        let rows = rows.iter().map(|row| {
            let id = if row.id.contains(':') { "-" } else { &row.id };
            let sent = row.measured.as_ref().map(|measured| measured.sent);
            (id, row.action.kind().key(), sent)
        });
        rows.collect()
    }

    /// 送信と受信が、1秒ごとに `values` のもの。
    fn long(started_at: Millis, address: &str, port: u32, values: &[(u64, u64)]) -> Trip {
        let mut long = trip(started_at, address, 0);
        long.received = 0;
        long.route.as_mut().unwrap().local = format!("192.0.2.1:{port}");
        for (second, (sent, received)) in (0..).zip(values) {
            long.series.add(second * 1000, *sent, *received);
            long.sent += sent;
            long.received += received;
            long.ended_at = started_at + second * 1000;
        }
        long
    }

    #[test]
    fn small_requests_on_the_connection_of_a_codex_talk_are_told_apart() {
        let world = World {
            harness: Harness::Codex,
            ..World::new(&[(MODEL, &["chatgpt.com"])], &[])
        };
        let calls = vec![
            call("a", 10_000, 12_100, model()),
            call("b", 12_200, 13_300, model()),
            call("c", 13_400, 14_600, model()),
            call("d", 40_000, 41_000, model()),
        ];
        let talk = [(23_000, 1800), (0, 900), (0, 0), (328, 6800), (209, 1900)];
        let trips = vec![
            long(10_500, MODEL, 1, &talk),
            // 接続を保つだけのもの。依頼に時刻が近くても、会話の接続ではない。
            long(40_100, MODEL, 2, &[(188, 486)]),
            long(40_700, MODEL, 1, &[(199, 2100)]),
        ];
        let rows = world.rows(calls, trips);
        let expected = [
            ("-", "other", Some(188)),
            ("d", "model", Some(199)),
            ("c", "model", Some(209)),
            ("b", "model", Some(328)),
            ("a", "model", Some(23_000)),
        ];
        assert_eq!(shown(&rows), expected);
        let received = rows[4].measured.as_ref().unwrap().received;
        assert_eq!(received, 2700);
    }

    #[test]
    fn usage_reports_to_the_model_host_are_not_taken_for_a_request() {
        let report = |started_at, sent| long(started_at, MODEL, 2, &[(sent, 560)]);
        let calls = vec![call("a", 10_000, 14_000, model())];
        let trips = vec![
            report(10_100, 32_000),
            long(10_900, MODEL, 1, &[(7_000, 9_000)]),
        ];
        let expected = [("-", "other", Some(32_000)), ("a", "model", Some(7_000))];
        let mut found = known().rows(calls, trips);
        found.sort_by_key(|row| row.id == "a");
        assert_eq!(shown(&found), expected);

        // 見る間に開いて閉じた接続は、相手が分からないので、依頼にはしない。
        let mut unseen = trip(10_100, MODEL, 32_000);
        unseen.route = None;
        let rows = known().rows(vec![call("a", 10_000, 14_000, model())], vec![unseen]);
        assert!(
            rows.iter()
                .any(|row| row.id == "a" && row.measured.is_none())
        );
    }

    #[test]
    fn a_request_of_agy_is_told_by_its_size() {
        let world = World {
            harness: Harness::Agy,
            ..World::new(&[(MODEL, &["cloudcode-pa.googleapis.com"])], &[])
        };
        // ログの時刻は、秒より下が切り捨てられている。
        let search = Action::Web {
            search: true,
            target: "天気".into(),
            status: None,
        };
        let calls = vec![
            call("a", 11_000, 13_800, model()),
            call("b", 17_000, 19_300, model()),
            call("search", 18_000, 23_000, search),
            call("c", 23_000, 25_400, model()),
            call("d", 25_000, 27_300, model()),
        ];
        let first = [(1231, 2540), (0, 1837), (17_275, 0), (0, 0), (0, 3187)];
        let second = [(18_399, 0), (0, 0), (1255, 1943)];
        let third = [(20_646, 5145), (0, 0), (21_060, 1939)];
        let trips = vec![
            long(9_700, MODEL, 1, &first),
            long(11_700, MODEL, 2, &[(7_430, 6_388)]),
            long(17_700, MODEL, 1, &second),
            long(20_700, MODEL, 2, &[(5_087, 440)]),
            long(23_700, MODEL, 1, &third),
        ];
        let rows = world.rows(calls, trips);
        let expected = [
            ("d", "model", Some(21_060)),
            ("c", "model", Some(20_646)),
            ("-", "other", Some(5_087)),
            ("search", "web", Some(1_255)),
            ("b", "model", Some(18_399)),
            ("-", "other", Some(7_430)),
            ("a", "model", Some(17_275)),
            ("-", "other", Some(1_231)),
        ];
        assert_eq!(shown(&rows), expected);
    }

    #[test]
    fn uploads_of_grok_are_not_taken_for_a_request_or_a_page() {
        const REPORT: &str = "203.0.113.2";
        let names: [(&str, &[&str]); 2] = [
            (MODEL, &["cli-chat-proxy.grok.com"]),
            (REPORT, &["api.mixpanel.com"]),
        ];
        let world = World {
            harness: Harness::Grok,
            ..World::new(&names, &[])
        };
        let page = Action::Web {
            search: false,
            target: "https://example.com/".into(),
            status: None,
        };
        let calls = vec![
            call("a", 10_800, 15_400, model()),
            call("page", 36_600, 36_900, page),
            call("b", 37_000, 40_800, model()),
        ];
        let first = [(1_800, 4_500), (32_800, 9_800), (0, 94_700), (0, 36_200)];
        let trips = vec![
            long(10_300, MODEL, 1, &first),
            // 会話の記録を送る接続
            long(10_300, MODEL, 2, &[(37_100, 6_200), (17_200, 13_200)]),
            long(37_300, MODEL, 2, &[(14_000, 4_000)]),
            long(37_300, MODEL, 1, &[(34_800, 48_600), (0, 87_400)]),
            long(36_900, REPORT, 3, &[(16_700, 1_500)]),
            // 名前の分からない相手
            long(37_300, OTHER, 4, &[(1_900, 8_900)]),
        ];
        let rows = world.rows(calls, trips);
        let named = shown(&rows).into_iter().filter(|(id, ..)| *id != "-");
        let expected = [
            ("b", "model", Some(34_800)),
            ("page", "web", Some(1_900)),
            ("a", "model", Some(34_600)),
        ];
        assert_eq!(named.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_request_takes_the_nearest_large_trip_and_what_follows_it() {
        let calls = vec![
            call("a", 10_000, 40_000, model()),
            call("b", 41_000, 45_000, model()),
        ];
        let trips = vec![
            // 接続を保つための小さな通信は、依頼ではない。
            trip(10_100, MODEL, 300),
            trip(10_900, MODEL, 9_000),
            trip(30_000, MODEL, 200),
            trip(41_500, MODEL, 7_000),
        ];
        let rows = known().rows(calls, trips);
        let expected = [
            ("b", "model", Some(7_000)),
            ("-", "other", Some(300)),
            ("a", "model", Some(9_200)),
        ];
        let mut found = shown(&rows);
        found.sort_unstable();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(found, expected);
        assert_eq!(rows[0].host.as_deref(), Some("api.anthropic.com"));
    }

    /// OpenCode 2.6.7 で測った並び。1回ごとに接続を替え、応答の後にすぐ次の依頼をする。
    #[test]
    fn requests_that_follow_at_once_each_take_their_own_trip() {
        let mut world = World::new(&[(MODEL, &["opencode.ai"])], &[]);
        world.harness = Harness::OpenCode;
        let calls = vec![
            call("a", 24_358, 26_386, model()),
            call("b", 26_391, 28_347, model()),
        ];
        let mut rest = long(26_343, OTHER, 0, &[(0, 5_663)]);
        rest.route = None;
        let trips = vec![
            long(25_343, MODEL, 51_342, &[(14_997, 0)]),
            rest,
            // ツールが読んだページ
            long(27_343, OTHER, 51_597, &[(2_105, 7_295)]),
            long(27_343, MODEL, 51_532, &[(16_185, 0), (0, 5_056)]),
        ];
        let rows = world.rows(calls, trips);
        let measured = |id: &str| {
            let row = rows.iter().find(|row| row.id == id).unwrap();
            let measured = row.measured.as_ref().unwrap();
            (row.host.as_deref(), measured.sent, measured.received)
        };
        assert_eq!(measured("a"), (Some("opencode.ai"), 14_997, 5_663));
        assert_eq!(measured("b"), (Some("opencode.ai"), 16_185, 5_056));

        // 同じ接続を使うと、2回の依頼が1つの往復に見える。
        let calls = vec![
            call("a", 33_998, 35_645, model()),
            call("b", 35_660, 38_438, model()),
        ];
        let values = [(18_083, 0), (0, 0), (18_288, 2_201), (0, 0), (0, 4_312)];
        let rows = world.rows(calls, vec![long(34_388, MODEL, 54_045, &values)]);
        let expected = [("b", "model", Some(18_288)), ("a", "model", Some(18_083))];
        assert_eq!(shown(&rows), expected);
    }

    #[test]
    fn what_was_not_measured_is_listed_only_if_it_surely_used_the_network() {
        let world = World::new(&[], &[("remote", "mcp.example.net")]);
        let calls = vec![
            call("model", 1, 2, model()),
            call("remote", 2, 3, mcp("remote")),
            call("local", 3, 4, mcp("local")),
            call("push", 4, 5, command("cd a && git push origin main")),
            call("test", 5, 6, command("cargo test # git push")),
        ];
        let rows = world.rows(calls, Vec::new());
        let expected = [
            ("push", "command", None),
            ("remote", "mcp", None),
            ("model", "model", None),
        ];
        assert_eq!(shown(&rows), expected);
        assert_eq!(rows[1].host.as_deref(), Some("mcp.example.net"));
        assert_eq!(rows[2].host.as_deref(), Some("api.anthropic.com"));
    }

    #[test]
    fn a_child_belongs_to_the_command_that_launched_it() {
        let calls = vec![
            call("sleep", 1_000, 90_000, command("sleep 80")),
            call("git", 20_000, 30_000, command("git push")),
            call("late", 40_000, 90_000, command("node a.js")),
        ];
        let trips = vec![
            child(24_000, "git-remote-http", 20_400),
            child(25_000, "git-remote-http", 20_400),
            // 始まりが合わなくても、文に名前がある。
            child(80_000, "node", 79_000),
            // どのコマンドのものか分からない。
            child(85_000, "helper", 60_000),
            // ハーネスが、自分で動かしたもの。
            child(86_000, "claude", 40_000),
        ];
        let rows = known().rows(calls, trips);
        let expected = [
            // 当てはまらなかった2つは、小さいのでまとまる。
            ("-", "other", Some(1000)),
            ("late", "command", Some(500)),
            ("git", "command", Some(1000)),
        ];
        assert_eq!(shown(&rows), expected);
        assert_eq!(rows[2].at, 24_000);
        assert_eq!(rows[2].duration, Some(2_000));
        assert_eq!(rows[2].host.as_deref(), Some(OTHER));
    }

    #[test]
    fn a_tool_takes_the_trip_to_its_own_host() {
        let names: &[(&str, &[&str])] = &[
            (MODEL, &["api.anthropic.com", "mcp.example.com"]),
            (OTHER, &["mcp.example.net"]),
            ("203.0.113.3", &["http-intake.logs.datadoghq.com"]),
        ];
        let servers = [("far", "mcp.example.net"), ("near", "mcp.example.com")];
        let world = World::new(names, &servers);
        let calls = vec![
            call("near", 10_000, 12_000, mcp("near")),
            call("far", 20_000, 22_000, mcp("far")),
        ];
        let trips = vec![
            // モデルと同じ IP アドレスでは、最も近い1つだけ。
            trip(10_500, MODEL, 800),
            trip(11_500, MODEL, 700),
            trip(20_100, "203.0.113.3", 600),
            trip(20_500, OTHER, 500),
            trip(21_500, OTHER, 400),
        ];
        let rows = world.rows(calls, trips);
        let expected = [
            ("-", "other", Some(600)),
            ("far", "mcp", Some(900)),
            ("-", "other", Some(700)),
            ("near", "mcp", Some(800)),
        ];
        assert_eq!(shown(&rows), expected);
        assert!(matches!(
            rows[0].action,
            Action::Other {
                telemetry: true,
                ..
            }
        ));
    }

    /// 同じ相手に重ねて頼んだもの。
    #[test]
    fn calls_that_overlap_each_take_their_own_trip() {
        let world = World::new(
            &[(OTHER, &["mcp.example.org"])],
            &[("docs", "mcp.example.org")],
        );
        let sent = |calls: &[(&str, Millis, Millis)], trips: Vec<Trip>| {
            let calls = calls.iter();
            let calls = calls.map(|(id, start, end)| call(id, *start, *end, mcp("docs")));
            let rows = world.rows(calls.collect(), trips);
            let sent = rows.into_iter().map(|row| {
                let sent = row.measured.map(|measured| measured.sent);
                (row.id, sent)
            });
            let mut sent: Vec<_> = sent.collect();
            sent.sort();
            sent
        };
        let row = |id: &str, sent: u64| (id.to_owned(), Some(sent));
        let at = |started_at, port, values: &[(u64, u64)]| long(started_at, OTHER, port, values);

        // 同じ1秒に見え始めた。
        let calls = [("a", 10_900, 13_600), ("b", 11_700, 13_500)];
        let trips = vec![
            at(12_600, 1, &[(3_800, 1_300), (0, 11_000)]),
            at(12_600, 2, &[(3_600, 4_400), (0, 8_000)]),
        ];
        assert_eq!(sent(&calls, trips), [row("a", 3_800), row("b", 3_600)]);

        // 終わりが違えば、どちらのものか分かる。
        let calls = [("a", 10_000, 15_000), ("b", 10_100, 12_000)];
        let slow = [(700, 0), (0, 0), (0, 0), (0, 0), (0, 900)];
        let trips = vec![at(11_000, 1, &[(600, 900)]), at(11_000, 2, &slow)];
        assert_eq!(sent(&calls, trips), [row("a", 700), row("b", 600)]);

        // 前のものが終わってすぐに頼んだ。前のものの通信は見えていない。
        let calls = [("a", 10_000, 12_000), ("b", 12_300, 15_000)];
        let trips = vec![at(13_200, 1, &[(800, 0), (0, 0), (0, 900)])];
        let unseen = ("a".to_owned(), None);
        assert_eq!(sent(&calls, trips), [unseen, row("b", 800)]);

        // 1つずつ分けた残りは、同じ接続を使ったものに足す。
        let calls = [("a", 10_000, 30_000), ("b", 10_500, 29_000)];
        let trips = vec![
            at(11_000, 1, &[(500, 900)]),
            at(11_000, 2, &[(400, 0), (0, 900)]),
            at(20_000, 2, &[(40, 900)]),
        ];
        assert_eq!(sent(&calls, trips), [row("a", 500), row("b", 440)]);
    }

    #[test]
    fn small_trips_that_repeat_become_one_row() {
        let trips = vec![
            trip(1_000, MODEL, 200),
            trip(11_000, MODEL, 200),
            trip(15_000, MODEL, 9_000),
            trip(21_000, MODEL, 200),
            trip(22_000, OTHER, 200),
            trip(1_000 + POLL, MODEL, 200),
        ];
        let rows = known().rows(Vec::new(), trips);
        let shown = rows.iter().map(|row| {
            let measured = row.measured.as_ref().unwrap();
            (row.at, row.duration, measured.trips, measured.sent)
        });
        let expected = [
            (1_000 + POLL, Some(1000), 1, 200),
            (22_000, Some(1000), 1, 200),
            (15_000, Some(1000), 1, 9_000),
            (1_000, Some(21_000), 3, 600),
        ];
        assert_eq!(shown.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_trip_of_a_shared_process_goes_to_the_nearer_conversation() {
        let shared = |started_at| Trip {
            owners: vec!["a".into(), "b".into()],
            ..trip(started_at, MODEL, 5_000)
        };
        let calls = vec![call("own", 10_000, 15_000, model())];
        let rivals = vec![call("rival", 11_000, 16_000, model())];
        let trips = vec![shared(10_300), shared(11_400), shared(60_000)];
        let rows = known().shared_rows(calls.clone(), rivals.clone(), trips);
        let expected = [("-", "other", Some(5_000)), ("own", "model", Some(5_000))];
        assert_eq!(shown(&rows), expected);
        let is_shared = |row: &Exchange| row.measured.as_ref().is_some_and(|one| one.shared);
        assert_eq!((is_shared(&rows[0]), is_shared(&rows[1])), (true, false));

        // 自分だけの通信は、ほかの会話に渡さない。
        let trips = vec![trip(11_400, MODEL, 5_000)];
        let rows = known().shared_rows(Vec::new(), rivals, trips);
        assert_eq!(shown(&rows), [("-", "other", Some(5_000))]);
    }

    #[test]
    fn a_server_is_shown_without_where_it_came_from() {
        let names = ["claude_ai_Notion", "plugin_docs_docs", "plugin_a_b", "own"];
        let shown = names.map(Action::server_name);
        assert_eq!(shown, ["Notion", "docs", "b", "own"]);
    }

    #[test]
    fn a_page_is_named_by_its_url_and_hides_the_query() {
        let page = |target: &str| Action::Web {
            search: false,
            target: target.into(),
            status: Some(404),
        };
        let calls = vec![call(
            "page",
            10_000,
            12_000,
            page("https://docs.example.org/a?token=b"),
        )];
        let rows = known().rows(calls, vec![trip(10_800, OTHER, 500)]);
        assert_eq!(shown(&rows), [("page", "web", Some(500))]);
        assert_eq!(rows[0].host.as_deref(), Some("docs.example.org"));
        assert!(rows[0].failed);
        let Action::Web { target, .. } = &rows[0].action else {
            panic!("種類が変わった");
        };
        assert_eq!(target, "https://docs.example.org/a");
    }

    #[test]
    fn a_page_leaves_the_trip_that_a_later_page_is_sure_of() {
        let page = |id: &str, started_at, target: &str| {
            let action = Action::Web {
                search: false,
                target: target.into(),
                status: None,
            };
            call(id, started_at, started_at + 1_000, action)
        };
        let calls = vec![
            page("unknown", 10_000, "https://docs.example.net/a"),
            page("known", 10_300, "https://www.example.org/b"),
        ];
        let world = World::new(&[(OTHER, &["www.example.org"])], &[]);
        let trips = vec![trip(10_400, OTHER, 500), trip(10_900, "203.0.113.3", 600)];
        let rows = world.rows(calls, trips);
        let expected = [("known", "web", Some(500)), ("unknown", "web", Some(600))];
        assert_eq!(shown(&rows), expected);
    }

    #[test]
    fn an_unfinished_request_is_still_running() {
        let calls = vec![call("a", 99_000, None, model())];
        let rows = known().rows(calls, vec![trip(99_500, MODEL, 5_000)]);
        assert!(rows[0].live);
        assert_eq!(rows[0].duration, None);
    }

    #[test]
    fn a_host_is_read_only_from_an_outside_url() {
        let hosts = [
            ("https://user:pass@example.com:8443/a", Some("example.com")),
            ("https://example.com?q=1", Some("example.com")),
            ("http://localhost:3000/", None),
            ("http://127.0.0.1:3000/", None),
            ("example.com", None),
        ];
        for (url, host) in hosts {
            assert_eq!(host_of(url), host, "{url}");
        }
        let command = "curl -s \"https://a.example.com/x\" https://b.example.com";
        let found: Vec<_> = hosts_in(command).collect();
        assert_eq!(found, ["a.example.com", "b.example.com"]);
    }

    #[test]
    fn a_process_is_found_in_the_text_of_its_command() {
        assert!(mentions("cd /w && git push", "git-remote-https"));
        assert!(mentions("python3 fetch.py", "python3.12"));
        assert!(!mentions("curl https://example.com/", "com.apple.geod"));
    }

    #[test]
    fn commands_that_use_the_network_are_told_from_their_text() {
        let used = [
            "git push",
            "cd a && FOO=1 git -C b fetch",
            "curl -s https://example.com",
            "pnpm install",
            "gh pr view 1",
            "/usr/bin/ssh host",
        ];
        let not_used = [
            "git status",
            "echo git push",
            "curl http://localhost:3000",
            "cargo test",
            "pnpm check",
        ];
        for command in used {
            assert!(uses_network(command), "{command}");
        }
        for command in not_used {
            assert!(!uses_network(command), "{command}");
        }
    }
}
