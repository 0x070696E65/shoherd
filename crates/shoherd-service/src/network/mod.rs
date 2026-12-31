//! セッションごとの、外との通信の一覧。

mod export;
mod log;
mod names;
mod recorder;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use shoherd_adapters::{CallReader, HarnessHomes, Moment, Resolver, mcp_hosts, read_contents};
use shoherd_core::{
    Action, ActionKind, Call, Contents, Exchange, Harness, Kin, Material, Millis, ProcessState,
    Session, Trip, exchanges,
};

use self::log::{Span, TrafficLog};
use self::names::Names;
use self::recorder::{Recorder, Runner};
use crate::context::{mark_of, write_private};
use crate::monitor::Monitor;
use crate::service::{Error, Service, lock};

const FOLDER: &str = "network";
/// 古い記録を消す間隔。
const CLEAN: Duration = Duration::from_secs(60 * 60);
/// 親をたどれなかった通信のコマンドを、これだけ前から探す。
const RECENT: Millis = 2 * 60_000;
/// 読みかけの会話ログを覚えておく数。
const MAX_READINGS: usize = 6;
/// MCP の設定を読み直す間隔。
const SETTING: Duration = Duration::from_secs(60);
/// 最後の通信から、表示が「通信中」でなくなるまでより長い時間
const SETTLED: Millis = 5_000;
/// 一度に画面に渡す行数。
const PAGE: usize = 100;

/// 一覧での行の位置。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Place {
    pub at: Millis,
    pub id: String,
}

/// 一覧の、どの行を読むか。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    /// 新しいほうから
    Latest,
    /// 最も新しいものから、この行まで
    Until(Place),
    /// この行より古いもの
    Before(Place),
}

/// 画面に出す内容。
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkView {
    /// 読んだ記録の印
    pub mark: String,
    /// 新しい順
    pub rows: Vec<NetworkRow>,
    /// これより古い行があるか
    pub more: bool,
    /// 選んだ種類の、すべての行の数
    pub total: usize,
    pub counts: BTreeMap<&'static str, usize>,
    /// すべての行の、測った分の合計
    pub sent: u64,
    pub received: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkRow {
    #[serde(flatten)]
    pub exchange: Exchange,
    /// この行より前は測っていないとき、測り始めた時刻
    pub measured_from: Option<Millis>,
}

pub struct Network {
    recording: Mutex<Recording>,
    readings: Mutex<Vec<Reading>>,
    servers: Mutex<Servers>,
    /// 会話の中で呼ばれた MCP の相手
    called: Mutex<HashSet<String>>,
    names: Arc<Names>,
}

struct Recording {
    recorder: Recorder,
    log: TrafficLog,
    recent: Recent,
    cleaned_at: Option<Instant>,
}

/// 1つのセッションの、読みかけの会話ログ。
struct Reading {
    id: String,
    calls: CallReader,
}

/// MCP のサーバーの名前と、その相手。
type Hosts = HashMap<String, String>;

/// 設定から読んだ、ツールと作業フォルダごとの MCP の相手と、読んだ時刻。
#[derive(Default)]
struct Servers(HashMap<(Harness, Option<PathBuf>), (Instant, Hosts)>);

impl Servers {
    fn of(&mut self, session: &Session, homes: &HarnessHomes, home: &Path) -> &Hosts {
        self.0.retain(|_, (read_at, _)| read_at.elapsed() < SETTING);
        let key = (session.harness, session.cwd.clone());
        let read = || mcp_hosts(session.harness, homes, home, session.cwd.as_deref());
        let (_, servers) = (self.0.entry(key)).or_insert_with(|| (Instant::now(), read()));
        servers
    }
}

impl Network {
    pub fn new(config: &Path, resolver: Arc<dyn Resolver>) -> Self {
        let folder = config.join(FOLDER);
        let names = Names::open(folder.join("names.json"), resolver);
        Self {
            recording: Mutex::new(Recording {
                recorder: Recorder::default(),
                log: TrafficLog::open(folder),
                recent: Recent::default(),
                cleaned_at: None,
            }),
            readings: Mutex::default(),
            servers: Mutex::default(),
            called: Mutex::default(),
            names: Arc::new(names),
        }
    }
}

impl Recording {
    fn save(&self, trips: &[Trip]) {
        for trip in trips {
            // 書けなくても監視は続ける。
            let _ = self.log.add(trip);
        }
    }

    fn stop(&mut self) {
        let rest = self.recorder.finish();
        self.save(&rest);
        let _ = self.log.stopped();
    }

    /// 測れていた期間を覚える。
    fn cover(&mut self, moments: &[Moment], now: Millis) {
        let firsts = moments.iter().filter(|moment| moment.is_first);
        let started_at = firsts.map(|moment| moment.at).next_back();
        if let Some(at) = moments.last().map(|moment| moment.at) {
            let from = started_at.unwrap_or(at);
            let _ = self.log.measured(from, at.min(now), started_at.is_some());
        }
    }
}

fn runners(sessions: &[Session]) -> Vec<Runner> {
    let alive = [ProcessState::Alive, ProcessState::Shared];
    let runners = sessions.iter().filter_map(|session| {
        let process = &session.process;
        Some(Runner {
            id: session.id.clone(),
            pid: process.pid.filter(|_| alive.contains(&process.state))?,
            is_busy: session.status.is_processing(),
            last_io: session.last_io,
        })
    });
    runners.collect()
}

/// 測った往復と会話ログの、会話ごとの材料。
struct Gathered {
    calls: Vec<Call>,
    rivals: Vec<Call>,
    trips: Vec<Trip>,
    servers: Hosts,
}

impl Service {
    /// 測った通信を、今のセッションに割り当てて残す。
    pub(crate) fn record_traffic(&self, monitor: &Monitor, sessions: &[Session]) {
        if self.is_read_only() || !self.ports.traffic.start() {
            return;
        }
        let now = (self.ports.now)();
        let moments = self.ports.traffic.take();
        let mut recording = lock(&self.network.recording);
        let recording = &mut *recording;
        recording.cover(&moments, now);
        recording.recorder.read(moments);

        let mut calls: Option<Vec<(&Session, Vec<Call>)>> = None;
        let recent = &mut recording.recent;
        let guess = |trip: &Trip| {
            let calls = calls.get_or_insert_with(|| recent.calls(monitor, sessions, now));
            launcher(calls, trip, now)
        };
        let ended = recording.recorder.settle(&runners(sessions), now, guess);
        recording.save(&ended);

        let open = sessions
            .iter()
            .flat_map(|session| recording.recorder.open_of(&session.id));
        let routes = open.chain(ended).filter_map(|trip| trip.route);
        let addresses: HashSet<_> = routes.map(|route| route.address).collect();
        let unknown = self.network.names.unknown(addresses, now);
        if !unknown.is_empty() {
            let recent = &mut recording.recent;
            let calls = calls.get_or_insert_with(|| recent.calls(monitor, sessions, now));
            self.note_called(monitor, calls);
        }
        let hosts: Vec<_> = lock(&self.network.called).iter().cloned().collect();
        self.network.names.ask(unknown, &hosts, now);

        if recording.cleaned_at.is_none_or(|at| at.elapsed() > CLEAN) {
            recording.cleaned_at = Some(Instant::now());
            recording.recent = Recent::default();
            let since = now - self.settings().listed_for();
            let _ = recording.log.forget(since);
            self.network.names.forget(since);
        }
    }

    /// 測るのをやめ、続いている通信も残す。
    pub fn stop_traffic(&self) {
        self.ports.traffic.stop();
        lock(&self.network.recording).stop();
    }

    /// 呼ばれた MCP の相手を覚える。
    ///
    /// 作業フォルダの設定に書いてあるだけの相手は、DNS に聞かない。だれが書いたか分からないため。
    fn note_called(&self, monitor: &Monitor, recent: &[(&Session, Vec<Call>)]) {
        let homes = self.settings().homes(monitor.detected_homes());
        let home = self.ports.home.clone().unwrap_or_default();
        let mut servers = lock(&self.network.servers);
        let mut called = lock(&self.network.called);
        for (session, calls) in recent {
            called.extend(called_hosts(calls, servers.of(session, &homes, &home)));
        }
    }

    /// 画面に出す内容。`seen` に前に読んだときの印を渡すと、変わっていなければ `None` を返す。
    pub fn network(
        &self,
        id: &str,
        seen: Option<&str>,
        kind: Option<ActionKind>,
        part: &Part,
    ) -> Result<Option<NetworkView>, Error> {
        let session = self.session(id)?;
        let log = self.log_of(&session)?;
        // 読む間に増えた分を次に読めるように、印は先に取る。規則は specs/Follow.tla
        let mark = self.network_mark(&session, &log);
        if seen == Some(mark.as_str()) {
            return Ok(None);
        }
        let mut view = self.all_traffic(&session, &log, mark, kind)?;
        view.more = cut(&mut view.rows, part);
        Ok(Some(view))
    }

    /// 選んだ種類の、すべての行。
    pub(crate) fn whole_network(
        &self,
        id: &str,
        kind: Option<ActionKind>,
    ) -> Result<NetworkView, Error> {
        let session = self.session(id)?;
        let log = self.log_of(&session)?;
        self.all_traffic(&session, &log, String::new(), kind)
    }

    fn all_traffic(
        &self,
        session: &Session,
        log: &Path,
        mark: String,
        kind: Option<ActionKind>,
    ) -> Result<NetworkView, Error> {
        let rows = self.exchanges(session, log)?;
        let mut counts = BTreeMap::new();
        let (mut sent, mut received) = (0, 0);
        for row in &rows {
            *counts.entry(row.action.kind().key()).or_default() += 1;
            if let Some(measured) = &row.measured {
                sent += measured.sent;
                received += measured.received;
            }
        }
        let is_shown = |row: &Exchange| kind.is_none_or(|kind| row.action.kind() == kind);
        let rows: Vec<_> = rows.into_iter().filter(is_shown).collect();
        let total = rows.len();
        let spans = lock(&self.network.recording).log.spans().to_vec();
        Ok(NetworkView {
            mark,
            rows: divided(rows, &spans),
            more: false,
            total,
            counts,
            sent,
            received,
        })
    }

    /// 1つの行で、送った内容と受け取った内容。
    pub fn network_contents(&self, id: &str, row: &Place) -> Result<Contents, Error> {
        let session = self.session(id)?;
        let log = self.log_of(&session)?;
        Ok(read_contents(session.harness, &log, &row.id, row.at)?)
    }

    fn network_mark(&self, session: &Session, log: &Path) -> String {
        let calls = CallReader::new(session.harness, log.to_owned());
        let recording = lock(&self.network.recording);
        let now = (self.ports.now)();
        let open = recording.recorder.open_of(&session.id);
        let last = open.iter().map(|trip| trip.ended_at).max();
        let live = open.iter().filter(|trip| now - trip.ended_at < SETTLED);
        format!(
            "{} {} {} {} {last:?} {} {}",
            mark_of(&calls.files()),
            recording.log.size(&session.id),
            session.status.is_processing(),
            open.len(),
            live.count(),
            self.network.names.version(),
        )
    }

    /// 新しい順の、すべての行。
    fn exchanges(&self, session: &Session, log: &Path) -> Result<Vec<Exchange>, Error> {
        let now = (self.ports.now)();
        let since = now - self.settings().listed_for();
        let gathered = self.gather(session, log, since)?;
        Ok(exchanges(Material {
            harness: session.harness,
            calls: gathered.calls,
            rivals: gathered.rivals,
            trips: gathered.trips,
            names: &self.network.names.all(),
            servers: &gathered.servers,
            now,
        }))
    }

    fn gather(&self, session: &Session, log: &Path, since: Millis) -> Result<Gathered, Error> {
        let mut trips = {
            let recording = lock(&self.network.recording);
            let mut trips = recording.log.read(&session.id);
            trips.extend(recording.recorder.open_of(&session.id));
            trips
        };
        trips.retain(|trip| trip.ended_at >= since);
        // 同じプロセスで動く会話のものは、両方のログを見ないと、どちらのものか分からない。
        let owners = trips.iter().flat_map(|trip| &trip.owners);
        let others: HashSet<_> = owners.filter(|id| **id != session.id).cloned().collect();
        let homes = self.homes();
        let home = self.ports.home.clone().unwrap_or_default();
        let mut rivals = Vec::new();
        for other in others {
            if let Ok(other) = self.session(&other)
                && let Ok(log) = self.log_of(&other)
            {
                let (calls, _) = self.read_calls(&other, &log, since, &homes, &home)?;
                rivals.extend(calls);
            }
        }
        let (calls, servers) = self.read_calls(session, log, since, &homes, &home)?;
        Ok(Gathered {
            calls,
            rivals,
            trips,
            servers,
        })
    }

    fn read_calls(
        &self,
        session: &Session,
        log: &Path,
        since: Millis,
        homes: &HarnessHomes,
        home: &Path,
    ) -> io::Result<(Vec<Call>, Hosts)> {
        let mut readings = lock(&self.network.readings);
        let is_same = |one: &Reading| one.id == session.id && one.calls.log() == log;
        let known = readings.iter().position(is_same);
        let mut reading = known.map_or_else(
            || Reading {
                id: session.id.clone(),
                calls: CallReader::new(session.harness, log.to_owned()),
            },
            |index| readings.remove(index),
        );
        let calls = reading.calls.read(since);
        // 最後に使ったものを、後ろに置く。
        readings.push(reading);
        if readings.len() > MAX_READINGS {
            readings.remove(0);
        }
        let mut calls = calls?;
        if !session.status.is_processing() {
            // 途中で終わったものは、終わりが書かれていない。
            for call in &mut calls {
                let ended_at = session.last_io.max(call.started_at);
                call.ended_at.get_or_insert(ended_at);
            }
        }
        let servers = lock(&self.network.servers).of(session, homes, home).clone();
        Ok((calls, servers))
    }

    /// すべての行を、選んだ場所のファイルに書き出す。取り消したら `false`
    pub fn export_network(&self, id: &str) -> Result<bool, Error> {
        let session = self.session(id)?;
        let log = self.log_of(&session)?;
        let now = (self.ports.now)();
        let name = export::file_name(&session, now);
        let Some(path) = self.ports.desktop.pick_save(&name)? else {
            return Ok(false);
        };
        let rows = self.exchanges(&session, &log)?;
        let spans = lock(&self.network.recording).log.spans().to_vec();
        write_private(&path, &export::text(&session, &rows, &spans, now))?;
        Ok(true)
    }
}

/// 処理中のセッションの、最近のやりとり。画面に出すものと違い、古いところは読まない。
#[derive(Default)]
struct Recent(HashMap<PathBuf, CallReader>);

impl Recent {
    fn calls<'a>(
        &mut self,
        monitor: &Monitor,
        sessions: &'a [Session],
        now: Millis,
    ) -> Vec<(&'a Session, Vec<Call>)> {
        let is_recent =
            |session: &&Session| session.status.is_processing() || now - session.last_io < RECENT;
        let mut old = std::mem::take(&mut self.0);
        let mut calls = |session: &Session| {
            let logs = monitor.logs_of(&session.id).into_iter();
            let read = |log: PathBuf| {
                let known = old.remove(&log);
                let mut reader =
                    known.unwrap_or_else(|| CallReader::new(session.harness, log.clone()));
                let calls = reader.read(now - RECENT).unwrap_or_default();
                self.0.insert(log, reader);
                calls
            };
            logs.flat_map(read).collect()
        };
        let sessions = sessions.iter().filter(is_recent);
        sessions.map(|session| (session, calls(session))).collect()
    }
}

fn called_hosts(calls: &[Call], servers: &Hosts) -> HashSet<String> {
    let hosts = calls.iter().filter_map(|call| match &call.action {
        Action::Mcp { server, .. } => servers.get(server).cloned(),
        _ => None,
    });
    hosts.collect()
}

/// `trip` のプロセスを動かしたコマンドがある会話と、そのハーネス。
fn launcher(recent: &[(&Session, Vec<Call>)], trip: &Trip, now: Millis) -> Option<(String, Kin)> {
    let started = recent.iter().flat_map(|(session, calls)| {
        let calls = calls.iter().filter(|call| call.ran(trip, now));
        calls.map(|call| (trip.started_at - call.started_at, *session))
    });
    let (_, session) = started.min_by_key(|(gap, _)| gap.abs())?;
    let name = match session.harness {
        Harness::ClaudeCode => "claude",
        harness => harness.key(),
    };
    let kin = Kin {
        pid: session.process.pid?,
        name: name.to_owned(),
        started_at: None,
    };
    Some((session.id.clone(), kin))
}

/// `part` の行だけにする。さらに古い行があれば `true`
fn cut(rows: &mut Vec<NetworkRow>, part: &Part) -> bool {
    // 新しい順に並んでいる。行が増えたり消えたりしても、続きがずれないように、番号では数えない。
    let place = |row: &NetworkRow| (row.exchange.at, row.exchange.id.clone());
    let end = match part {
        Part::Latest => PAGE,
        Part::Until(Place { at, id }) => {
            rows.partition_point(|row| place(row) >= (*at, id.clone()))
        }
        Part::Before(Place { at, id }) => {
            let start = rows.partition_point(|row| place(row) >= (*at, id.clone()));
            rows.drain(..start);
            PAGE
        }
    };
    let more = rows.len() > end;
    rows.truncate(end);
    more
}

/// 測っていなかった期間との境目に、印を付ける。
fn divided(rows: Vec<Exchange>, spans: &[Span]) -> Vec<NetworkRow> {
    let starts: Vec<_> = spans.iter().map(|span| span.from).collect();
    let times: Vec<_> = rows
        .iter()
        .map(|row| (row.at, row.measured.is_some()))
        .collect();
    let rows = rows.into_iter().enumerate();
    rows.map(|(index, exchange)| {
        let older = times.get(index + 1).filter(|(_, is_measured)| !is_measured);
        let start = older.and_then(|(at, _)| {
            let between = starts
                .iter()
                .filter(|start| at < start && **start <= exchange.at);
            between.max().copied()
        });
        NetworkRow {
            measured_from: start,
            exchange,
        }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shoherd_core::Measured;

    fn row(at: Millis, is_measured: bool) -> Exchange {
        Exchange {
            id: at.to_string(),
            at,
            duration: None,
            live: false,
            host: None,
            action: Action::Other {
                process: String::new(),
                telemetry: false,
            },
            failed: false,
            measured: is_measured.then(Measured::default),
        }
    }

    #[test]
    fn a_line_is_drawn_where_measuring_began() {
        let span = |from, to| Span { from, to };
        let rows = vec![row(90, true), row(70, true), row(40, false), row(30, false)];
        let marks = |rows, spans: &[Span]| {
            let rows: Vec<NetworkRow> = divided(rows, spans);
            let marks = rows.into_iter().map(|row| row.measured_from);
            marks.collect::<Vec<_>>()
        };
        let spans = [span(10, 20), span(50, 100)];
        assert_eq!(marks(rows, &spans), [None, Some(50), None, None]);
        // 測っていた間の、量の分からない行には引かない。
        let rows = vec![row(90, true), row(70, false)];
        assert_eq!(marks(rows, &spans), [None, None]);
    }

    #[test]
    fn pages_follow_each_other_while_rows_are_added() {
        let count = 250;
        let all = |newest: Millis| {
            let rows = (0..newest).rev().map(|at| row(at / 2, true));
            divided(rows.collect(), &[])
        };
        let place = |row: &NetworkRow| Place {
            at: row.exchange.at,
            id: row.exchange.id.clone(),
        };
        let mut first = all(count * 2);
        first.dedup_by_key(|row| row.exchange.at);
        let whole = first.len();
        assert!(cut(&mut first, &Part::Latest));
        assert_eq!(first.len(), PAGE);
        let edge = place(&first[PAGE - 1]);

        // 新しい行が増えても、続きは同じ所から始まる。
        let mut later = all(count * 2 + 20);
        later.dedup_by_key(|row| row.exchange.at);
        let mut head = divided(later.iter().map(|row| row.exchange.clone()).collect(), &[]);
        assert!(cut(&mut head, &Part::Until(edge.clone())));
        assert_eq!(head.len(), PAGE + 10);
        assert!(cut(&mut later, &Part::Before(edge)));
        assert_eq!(later[0].exchange.at, first[PAGE - 1].exchange.at - 1);
        let edge = place(&later[PAGE - 1]);
        let mut last = all(count * 2);
        last.dedup_by_key(|row| row.exchange.at);
        assert!(!cut(&mut last, &Part::Before(edge)));
        assert_eq!(last.len(), whole - PAGE * 2);
    }

    #[test]
    fn a_server_that_was_only_set_up_is_not_looked_up() {
        let host = |name: &str| (name.to_owned(), format!("{name}.example.com"));
        let servers = Hosts::from([host("docs"), host("unused")]);
        let calls = [Call {
            id: "a".into(),
            started_at: 0,
            ended_at: None,
            action: Action::Mcp {
                server: "docs".into(),
                tool: "search".into(),
            },
        }];
        let expected = HashSet::from(["docs.example.com".to_owned()]);
        assert_eq!(called_hosts(&calls, &servers), expected);
    }
}
