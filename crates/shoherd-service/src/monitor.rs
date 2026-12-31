//! 定期監視。ログ、プロセス、設定から `Snapshot` を作る。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use shoherd_adapters::{
    AgyReader, ClaudeProcess, CmuxReader, CmuxSurface, CodexServers, GrokReader, HarnessHomes,
    LogFile, LogTail, OpenCodeReader, OrcaReader, ProcessPlace, ProcessSource, ProcessTable,
    T3Reader, T3Thread, claude_processes, codex_thread_names, opencode_database, orca_home,
    recent_logs, t3_home,
};
use shoherd_core::{
    Alert, AlertKind, AlertTracker, Footprint, Harness, Millis, Origin, Recent, Session, Snapshot,
    TerminateBlock,
};

use crate::codex_cli::CodexCli;
use crate::processes::{ProcessId, ProcessTracker, Scan, origin_of};
use crate::row::{Round, Terminals, Watched, session_key};
use crate::settings::{Settings, Store};

/// 監視がこれ以上途切れたら、スリープしていたとみなす。
const GAP: Millis = 60_000;
/// あるセッションのものだと、今確かめられたプロセス。
pub struct Owned {
    /// ハーネスを先頭に、子プロセスが続く
    pub targets: Vec<ProcessId>,
    pub blocked: Option<TerminateBlock>,
    pub table: ProcessTable,
}

/// 会話が使用中かを確かめる材料。取れなかったものは `None`
pub struct Running {
    pub table: Option<ProcessTable>,
    pub claude: Option<Vec<ClaudeProcess>>,
    pub places: Vec<ProcessPlace>,
}

pub struct Monitor {
    detected: HarnessHomes,
    source: Box<dyn ProcessSource>,
    own_pid: u32,
    logs: HashMap<PathBuf, Watched>,
    names: ThreadNames,
    tracker: ProcessTracker,
    codex_cli: CodexCli,
    codex_servers: CodexServers,
    alerts: AlertTracker,
    recent: Recent,
    t3: T3Reader,
    orca: OrcaReader,
    cmux: CmuxReader,
    agy: AgyReader,
    grok: GrokReader,
    opencode: OpenCodeReader,
    terminals: Terminals,
    terminating: HashSet<String>,
    last_tick: Option<Millis>,
    awake_since: Millis,
}

#[derive(Default)]
struct ThreadNames {
    stamps: Vec<(PathBuf, std::time::SystemTime)>,
    names: HashMap<String, String>,
}

impl ThreadNames {
    fn refresh(&mut self, homes: &HarnessHomes) {
        let stamp = |home: &Path| {
            let index = home.join("session_index.jsonl");
            let modified = std::fs::metadata(&index).and_then(|metadata| metadata.modified());
            Some((index, modified.ok()?))
        };
        let stamps: Vec<_> = homes.of(Harness::Codex).filter_map(stamp).collect();
        if stamps != self.stamps {
            let names = homes.of(Harness::Codex).map(codex_thread_names);
            self.names = names.flat_map(Result::unwrap_or_default).collect();
            self.stamps = stamps;
        }
    }
}

/// 動いている Claude Code の記録。読めない場所があれば、動いているか分からないので `None`
fn all_claude_processes(homes: &HarnessHomes) -> Option<Vec<ClaudeProcess>> {
    let mut found = Vec::new();
    for home in homes.of(Harness::ClaudeCode) {
        match claude_processes(home) {
            Ok(processes) => found.extend(processes),
            // 会話もなければ、調べるものがない。
            Err(_) if !home.join("projects").exists() => {}
            Err(_) => return None,
        }
    }
    Some(found)
}

impl Monitor {
    pub fn new(detected: HarnessHomes, source: Box<dyn ProcessSource>, own_pid: u32) -> Self {
        Self {
            detected,
            source,
            own_pid,
            logs: HashMap::new(),
            names: ThreadNames::default(),
            tracker: ProcessTracker::default(),
            codex_cli: CodexCli::default(),
            codex_servers: CodexServers::default(),
            alerts: AlertTracker::default(),
            recent: Recent::default(),
            t3: T3Reader::default(),
            orca: OrcaReader::default(),
            cmux: CmuxReader::default(),
            agy: AgyReader::default(),
            grok: GrokReader::default(),
            opencode: OpenCodeReader::default(),
            terminals: HashMap::new(),
            terminating: HashSet::new(),
            last_tick: None,
            awake_since: 0,
        }
    }

    /// 1回分の監視をする。
    pub fn tick(&mut self, store: &Store, now: Millis) -> (Snapshot, Vec<Alert>) {
        let settings = store.settings();
        if self.last_tick.is_some_and(|last| now - last > GAP) {
            self.awake_since = now;
        }
        self.last_tick = Some(now);

        let scan = self.scan(store, now);
        self.follow_servers(scan.table.as_ref());
        let homes = settings.homes(&self.detected);
        self.read_logs(&homes, settings, &scan, now);
        // 会話ログの後に読む。先に読むと、その間に始まった処理の途中の発言を、完了と間違える。
        if settings.agy {
            self.agy.refresh(&homes);
        }
        let is_grok = |watched: &Watched| watched.tail.harness() == Harness::Grok;
        let grok = self.logs.iter().filter(|(_, watched)| is_grok(watched));
        let grok = grok.map(|(path, watched)| (path.as_path(), watched.tail.facts()));
        self.grok.refresh(grok, now);
        self.names.refresh(&homes);
        let mut scan = self.match_codex_cli(scan);
        // 聞く相手は CLI が動かすサーバーなので、終わっていない CLI の会話があるときだけ聞く。
        // 端末を閉じても、サーバーは会話を動かし続ける。
        let is_open = |watched: &Watched| {
            let log = watched.tail.facts();
            let is_cli = log.is_subagent || origin_of(log) == Origin::CodexCli;
            let turn = log.turn.as_ref();
            watched.tail.harness() == Harness::Codex
                && is_cli
                && turn.is_some_and(|turn| turn.ended.is_none())
        };
        if self.logs.values().any(is_open) {
            let homes = homes.of(Harness::Codex);
            scan.codex_asking = self.codex_servers.asking(homes, now);
        }
        let round = Round {
            store,
            scan: &scan,
            // 監視しない設定でも、どのセッションがそのアプリのものかを知るために読む。
            t3: self.t3.refresh(&homes.t3),
            surfaces: self.cmux.refresh(&homes.cmux),
            orca: self.orca.refresh(&homes.orca),
            agy: &self.agy,
            grok: &self.grok,
            names: &self.names.names,
            terminating: &self.terminating,
            awake_since: self.awake_since,
            now,
        };
        let mut sessions = Vec::new();
        let mut edited = HashMap::new();
        let mut side_chats = HashSet::new();
        let mut known = HashSet::new();
        for (path, watched) in &self.logs {
            let row = round.row(path, watched, &mut self.tracker, &mut self.terminals);
            let Some(row) = row else { continue };
            // 出さないものも覚えておく。忘れると、どのアプリのものか分からなくなって一覧に出る。
            known.insert(row.session.id.clone());
            if !settings.watches(row.session.origin) {
                continue;
            }
            if let Some(trees) = row.edited {
                edited.insert(row.session.id.clone(), trees);
            }
            if row.is_side_chat {
                side_chats.insert(row.session.id.clone());
            }
            sessions.push(row.session);
        }

        self.tracker.retain(|id| known.contains(id));
        self.terminals.retain(|id, _| known.contains(id));
        add_conflicts(&mut sessions, &edited);
        sessions.sort_by(|a, b| b.last_io.cmp(&a.last_io).then_with(|| a.id.cmp(&b.id)));

        // 終了の途中では、ハーネスが先に消えて一時的に「中断」になる。
        let muted = |id: &str| self.terminating.contains(id);
        let mut alerts = self
            .alerts
            .update(&sessions, muted, settings.repeat_after(), now);
        // 利用者が見ている横で返事をするだけなので、終わったことを知らせない。
        alerts.retain(|alert| {
            alert.kind != AlertKind::Completed || !side_chats.contains(&alert.session_id)
        });
        self.recent.add(now, Footprint::of(&sessions));
        let snapshot = Snapshot {
            taken_at: now,
            ready: true,
            sessions,
            machine: self.source.machine(),
            recent: self.recent.list(),
        };
        (snapshot, alerts)
    }

    /// 監視を一時停止する。止めている間に起きたことは、再開した後も知らせない。
    pub fn pause(&mut self) {
        self.alerts.pause();
    }

    /// 終了の途中の印を付ける。付いている間は通知せず、二重に終了させない。
    ///
    /// すでに付いていれば `false` を返す。
    pub fn begin_terminating(&mut self, id: &str) -> bool {
        self.terminating.insert(id.to_owned())
    }

    pub fn end_terminating(&mut self, id: &str) {
        self.terminating.remove(id);
    }

    /// 一覧の行の元になった会話ログ。
    pub fn logs_of(&self, id: &str) -> Vec<PathBuf> {
        let is_own = |watched: &Watched| {
            let log = watched.tail.facts();
            !log.is_subagent && session_key(watched.tail.harness(), log) == id
        };
        let own = self.logs.iter().filter(|(_, watched)| is_own(watched));
        own.map(|(path, _)| path.clone()).collect()
    }

    /// そのセッションのプロセスを、今の一覧と記録から決め直す。
    ///
    /// 同じプロセスが `/clear` などで別のセッションに移ることがあるので、前回の結果は使わない。
    pub fn owned(&mut self, store: &Store, id: &str, now: Millis) -> Option<Owned> {
        let facts = |watched: &Watched| watched.tail.facts().clone();
        let (harness, log) = self
            .logs
            .values()
            .find(|watched| session_key(watched.tail.harness(), watched.tail.facts()) == id)
            .map(|watched| (watched.tail.harness(), facts(watched)))?;
        let scan = self.scan(store, now);
        let scan = self.match_codex_cli(scan);
        let attached = self
            .tracker
            .attach(id, harness, origin_of(&log), &log, &scan);
        let table = scan.table?;
        let targets = self.tracker.targets(id, &table);
        Some(Owned {
            blocked: attached.view.blocked,
            targets,
            table,
        })
    }

    fn match_codex_cli(&mut self, mut scan: Scan) -> Scan {
        if let Some(table) = &scan.table {
            let logs = self.logs.values().map(|watched| watched.tail.facts());
            scan.codex_cli = self.codex_cli.update(table, logs, scan.now);
        }
        scan
    }

    fn scan(&mut self, store: &Store, now: Millis) -> Scan {
        let settings = store.settings();
        let homes = settings.homes(&self.detected);
        let claude = settings
            .claude_code
            .then(|| all_claude_processes(&homes))
            .flatten();
        Scan {
            claude,
            table: self.source.list(),
            codex_cli: HashMap::new(),
            codex_asking: HashMap::new(),
            opencode: opened(opencode_database(&homes.opencode)),
            own_pid: self.own_pid,
            now,
        }
    }

    /// 会話が使用中かを確かめる材料。監視をオフにしたハーネスも調べる。
    pub fn running(&mut self, homes: &HarnessHomes) -> Running {
        Running {
            table: self.source.list(),
            claude: all_claude_processes(homes),
            places: self.source.places(),
        }
    }

    pub fn list_processes(&mut self) -> Option<ProcessTable> {
        self.source.list()
    }

    /// T3 Code で、ハーネスのセッションに対応するスレッドを最後に見た時刻。
    pub fn t3_visited(&mut self, homes: &HarnessHomes, session_id: &str) -> Option<Millis> {
        self.t3_thread(homes, session_id)?.1.visited_at
    }

    /// ハーネスのセッションが動いている、または最後に動いていた cmux の画面。
    pub fn cmux_surface(&mut self, homes: &HarnessHomes, session_id: &str) -> Option<CmuxSurface> {
        self.cmux.refresh(&homes.cmux).get(session_id).cloned()
    }

    /// ハーネスのセッションに対応する、T3 Code のスレッドの ID と内容。
    pub fn t3_thread(
        &mut self,
        homes: &HarnessHomes,
        session_id: &str,
    ) -> Option<(&str, &T3Thread)> {
        self.t3.refresh(&homes.t3).thread_of(session_id)
    }

    /// T3 Code か Orca で、ハーネスのセッションに付いている名前。
    pub fn name_in_app(&mut self, homes: &HarnessHomes, session_id: &str) -> Option<String> {
        let thread = self.t3_thread(homes, session_id);
        thread
            .and_then(|(_, thread)| thread.title.clone())
            .or_else(|| {
                self.orca
                    .refresh(&homes.orca)
                    .names
                    .get(session_id)
                    .cloned()
            })
    }

    /// T3 Code が作り、今も残っている作業ツリーと、そのスレッド名。
    ///
    /// 容量の画面からゴミ箱へ移せるので、DB に書かれた場所をそのまま信じない。`..` やリンクをたどった先が、
    /// 保存先の `worktrees` の中にあるものだけを返す。
    pub fn t3_worktrees(&mut self, homes: &HarnessHomes) -> Vec<(PathBuf, Option<String>)> {
        let mut found: HashMap<PathBuf, Option<String>> = HashMap::new();
        for thread in self.t3.refresh(&homes.t3).threads.values() {
            let inside = thread.home.join("worktrees").canonicalize();
            let path = thread.worktree.as_ref().map(|path| path.canonicalize());
            if let (Ok(inside), Some(Ok(path))) = (inside, path)
                && path != inside
                && path.starts_with(&inside)
                && path.is_dir()
            {
                found.insert(path, thread.title.clone());
            }
        }
        found.into_iter().collect()
    }

    pub fn detected_homes(&self) -> &HarnessHomes {
        &self.detected
    }

    /// T3 Code と Orca のサーバーは、保存先を変えられる。開いている DB から見つけ、止まった後も覚えておく。
    fn follow_servers(&mut self, table: Option<&ProcessTable>) {
        let processes = table.into_iter().flat_map(ProcessTable::iter);
        for database in processes.flat_map(|process| &process.conversations) {
            let found = [
                (&mut self.detected.t3, t3_home(database)),
                (&mut self.detected.orca, orca_home(database)),
            ];
            for (homes, home) in found {
                let Some(home) = home else { continue };
                // 開いているファイルの場所は、リンクをたどった先になる。
                let is_same = |known: &PathBuf| {
                    known == home || known.canonicalize().is_ok_and(|known| known == home)
                };
                if !homes.iter().any(is_same) {
                    homes.push(home.to_owned());
                }
            }
        }
    }

    fn read_logs(&mut self, homes: &HarnessHomes, settings: &Settings, scan: &Scan, now: Millis) {
        let held = scan.table.iter().flat_map(ProcessTable::iter);
        let held = held.flat_map(|process| process.conversations.iter().map(String::as_str));
        let running: HashSet<_> = scan
            .claude
            .iter()
            .flatten()
            .map(|process| process.session_id.as_str())
            .chain(held)
            .collect();
        // 一覧に出すのは、この期間に更新があったか、プロセスが動いているセッション。
        let listed_for = settings.listed_for();
        let keep =
            |log: &LogFile| now - log.modified_at < listed_for || running.contains(log.stem());
        let mut found = Vec::new();
        for (harness, is_on) in [
            (Harness::ClaudeCode, settings.claude_code),
            (Harness::Codex, settings.codex),
            (Harness::Agy, settings.agy),
            (Harness::Grok, settings.grok),
        ] {
            if is_on {
                found.extend(recent_logs(homes, harness, keep));
            }
        }
        if !homes.others.is_empty() {
            // 保存先を写して分けたアカウントには、同じ会話がある。新しいほうだけを見る。
            found.sort_by_key(|log| std::cmp::Reverse(log.modified_at));
            let mut seen = HashSet::new();
            found.retain(|log| seen.insert((log.harness, log.stem().to_owned())));
        }

        let conversations = if settings.opencode {
            let database = opencode_database(&homes.opencode);
            self.opencode.refresh(&database, now - listed_for, now)
        } else {
            Vec::new()
        };

        let paths: HashSet<_> = (found.iter().map(|log| &log.path))
            .chain(conversations.iter().map(|(place, _)| place))
            .collect();
        self.logs.retain(|path, _| paths.contains(path));
        for (place, facts) in conversations {
            let watched = self.logs.entry(place.clone()).or_insert_with(|| Watched {
                tail: LogTail::new(Harness::OpenCode, place),
                subagent_at: None,
            });
            watched.tail.replace(facts);
        }
        for log in found {
            let watched = self
                .logs
                .entry(log.path.clone())
                .or_insert_with(|| Watched {
                    tail: LogTail::new(log.harness, log.path),
                    subagent_at: None,
                });
            watched.subagent_at = log.subagent_at;
            // 続きを読む処理は、増えていなければファイルの大きさを見るだけで終わる。
            // 1つのログが読めなくても、ほかのセッションの監視は続ける。
            let _ = watched.tail.update();
        }
    }
}

/// プロセスが開いているファイルと比べられる場所。途中にリンクがあると、別の場所に見える。
fn opened(path: PathBuf) -> PathBuf {
    path.canonicalize().unwrap_or(path)
}

/// 同じ作業ツリーを変更した、処理中のセッションどうしを結び付ける。
fn add_conflicts(sessions: &mut [Session], edited: &HashMap<String, HashSet<PathBuf>>) {
    for session in sessions {
        let Some(trees) = edited.get(&session.id) else {
            continue;
        };
        session.conflicts = edited
            .iter()
            .filter(|(id, others)| **id != session.id && !trees.is_disjoint(others))
            .map(|(id, _)| id.clone())
            .collect();
        session.conflicts.sort();
    }
}
