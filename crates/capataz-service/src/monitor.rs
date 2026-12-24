//! 定期監視。ログ、プロセス、設定から `Snapshot` を作る。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use capataz_adapters::git::{name_of, worktree_of};
use capataz_adapters::{
    AgyReader, ClaudeProcess, CmuxReader, CmuxSurface, HarnessHomes, LogFile, LogTail, ProcessInfo,
    ProcessSource, ProcessTable, T3Data, T3Pending, T3Reader, claude_processes, codex_thread_names,
    recent_logs,
};
use capataz_core::{
    Alert, AlertKind, AlertTracker, Delegation, Harness, Liveness, LogFacts, Millis, Origin,
    Session, Snapshot, Status, Summary, TerminateBlock, ToolCall, TurnEnd, display_line, judge,
    mask,
};

use crate::codex_cli::CodexCli;
use crate::herdr::is_herdr;
use crate::open::app_of;
use crate::processes::{ProcessId, ProcessTracker, REUSED, Scan, is_from_claude_app, origin_of};
use crate::settings::{Settings, Store};

/// 一覧に出すのは、この期間に更新があったか、プロセスが動いているセッション。
const LISTED_FOR: Millis = 24 * 60 * 60_000;
/// 監視がこれ以上途切れたら、スリープしていたとみなす。
const GAP: Millis = 60_000;
/// 画面に渡す文の長さの上限（文字数）
const MAX_TEXT: usize = 300;

struct Watched {
    tail: LogTail,
    subagent_at: Option<Millis>,
}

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
}

pub struct Monitor {
    detected: HarnessHomes,
    source: Box<dyn ProcessSource>,
    own_pid: u32,
    logs: HashMap<PathBuf, Watched>,
    names: ThreadNames,
    tracker: ProcessTracker,
    codex_cli: CodexCli,
    alerts: AlertTracker,
    t3: T3Reader,
    cmux: CmuxReader,
    agy: AgyReader,
    /// 最後に動いているのを見たときの端末。cmux でも Herdr でもなければ `None`
    terminals: HashMap<String, Option<Origin>>,
    terminating: HashSet<String>,
    last_tick: Option<Millis>,
    awake_since: Millis,
}

#[derive(Default)]
struct ThreadNames {
    stamp: Option<(PathBuf, std::time::SystemTime)>,
    names: HashMap<String, String>,
}

impl ThreadNames {
    fn refresh(&mut self, codex_home: &Path) {
        let index = codex_home.join("session_index.jsonl");
        let modified = std::fs::metadata(&index).and_then(|metadata| metadata.modified());
        let stamp = modified.ok().map(|modified| (index, modified));
        if stamp != self.stamp {
            self.names = codex_thread_names(codex_home).unwrap_or_default();
            self.stamp = stamp;
        }
    }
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
            alerts: AlertTracker::default(),
            t3: T3Reader::default(),
            cmux: CmuxReader::default(),
            agy: AgyReader::default(),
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

        let homes = settings.homes(&self.detected);
        let scan = self.scan(store, now);
        self.read_logs(&homes, settings, &scan, now);
        // 会話ログの後に読む。先に読むと、その間に始まった処理の途中の発言を、完了と間違える。
        if settings.agy {
            self.agy.refresh(&homes);
        }
        self.names.refresh(&homes.codex);
        let scan = self.match_codex_cli(scan);
        let empty = T3Data::default();
        let t3 = if settings.t3_code {
            self.t3.refresh(&homes.t3)
        } else {
            &empty
        };
        let no_surfaces = HashMap::new();
        let surfaces = if settings.cmux {
            self.cmux.refresh(&homes.cmux)
        } else {
            &no_surfaces
        };

        let mut sessions = Vec::new();
        let mut edited = HashMap::new();
        let mut side_chats = HashSet::new();
        for (path, watched) in &self.logs {
            let harness = watched.tail.harness();
            let mut log = watched.tail.facts().clone();
            if log.is_subagent || log.session_id.is_empty() {
                continue;
            }
            let agy = self.agy.conversation(path);
            if agy.is_some_and(|conversation| conversation.is_subagent) {
                continue;
            }
            let thread = t3.thread_of(&log.session_id);
            if thread.is_none() && is_from_claude_app(&log) {
                continue;
            }
            // 親が待っている間も、サブエージェントが書いていれば進んでいる。
            let is_open = log.turn.as_ref().is_some_and(|turn| turn.ended.is_none())
                || !log.background_agents.is_empty();
            if let Some(at) = watched.subagent_at.filter(|_| is_open) {
                log.last_io = log.last_io.max(at);
            }

            let id = session_key(harness, &log);
            let excluded = store.excluded().contains(&id);
            if thread.is_some_and(|(_, thread)| thread.is_side_chat) {
                side_chats.insert(id.clone());
            }
            let origin = match origin_of(&log) {
                Origin::T3Code if !settings.t3_code => Origin::Unknown,
                _ if thread.is_some() => Origin::T3Code,
                origin => origin,
            };
            let mut attached = self.tracker.attach(&id, harness, origin, &log, &scan);
            let is_alive = attached.facts.liveness == Liveness::Alive;
            let has_exited = matches!(attached.facts.liveness, Liveness::Ended { .. });
            if let Some(conversation) = agy {
                attached.facts.busy = conversation.complete(&mut log, has_exited, now);
            }
            let surface = surfaces.get(&log.session_id);
            if let Some(found) = terminal_of(attached.view.pid, surface, scan.table.as_ref()) {
                self.terminals.insert(id.clone(), found);
            }
            let is_cli = matches!(
                origin,
                Origin::ClaudeCli | Origin::CodexCli | Origin::AgyCli
            );
            let recorded = surface.map(|_| Origin::Cmux);
            let origin = match self.terminals.get(&id).copied().unwrap_or(recorded) {
                Some(terminal) if is_cli && (terminal != Origin::Cmux || settings.cmux) => terminal,
                _ => origin,
            };
            // 前のプロセスと一緒に終わったエージェントは、終わったという記録が残らない。
            if let Some(started_at) = attached.started_at {
                log.background_agents.retain(|_, at| *at >= started_at);
            }
            let Some(judged) = judge(
                &log,
                &attached.facts,
                settings.thresholds(),
                self.awake_since,
                now,
            ) else {
                continue;
            };
            let (mut status, mut summary) = (judged.status, judged.summary);
            // 応答は終わっていても、裏の処理の結果を待って自分で再開する。
            let has_ended = matches!(status, Status::Completed | Status::Waiting);
            let is_held = agy.is_some_and(|conversation| conversation.background) && !has_exited;
            let held = is_held.then_some(T3Pending {
                count: 1,
                needs_user: false,
            });
            let pending = t3.pending.get(&log.session_id).filter(|_| is_alive);
            if has_ended && let Some(pending) = pending.copied().or(held) {
                if pending.needs_user {
                    status = Status::Waiting;
                } else {
                    let count = pending.count;
                    (status, summary) = (Status::Running, Summary::BackgroundTasks { count });
                }
            }
            let mut process = attached.view;

            let started_at = log.turn.as_ref().and_then(|turn| turn.started_at);
            let is_terminated = store.terminated().iter().any(|mark| {
                mark.id == id
                    && attached.facts.liveness != Liveness::Alive
                    && log.last_io <= mark.at + 5_000
            });
            if self.terminating.contains(&id) {
                process.blocked = Some(TerminateBlock::InProgress);
            } else if is_terminated {
                (status, summary) = (Status::Stopped, Summary::StoppedByCapataz);
            }

            let place = log.cwd.as_deref().and_then(worktree_of);
            let project = place
                .as_ref()
                .map(|worktree| worktree.repository.clone())
                .or_else(|| log.cwd.as_deref().and_then(name_of))
                .unwrap_or_default();
            if !excluded && status.is_processing() {
                let trees: HashSet<_> = log
                    .edited_files
                    .iter()
                    .filter_map(|file| Some(worktree_of(file.parent()?)?.root))
                    .collect();
                edited.insert(id.clone(), trees);
            }

            let finished_at = finished_at(&log, status);
            let is_unread = |at| status == Status::Completed && store.is_unread(&id, at);
            sessions.push(Session {
                unread: finished_at.is_some_and(is_unread),
                harness,
                origin,
                title: thread
                    .and_then(|(_, thread)| thread.title.as_deref())
                    .and_then(|title| Some(shorten(&mask(&first_line(title)?))))
                    .or_else(|| title(harness, &log, &self.names.names)),
                status,
                summary: clean(summary),
                last_io: log.last_io,
                turn_started_at: started_at.filter(|_| status.is_processing()),
                finished_at,
                last_duration: duration(&log, status, &attached.facts.liveness),
                context_tokens: log.context_tokens,
                usage: log.usage.clone(),
                worktree: place.map(|worktree| worktree.root),
                cwd: log.cwd.clone(),
                project,
                process,
                conflicts: Vec::new(),
                delegation: thread.and_then(|(id, _)| delegation(t3, id, started_at)),
                excluded,
                color: store.color(&id),
                session_id: log.session_id,
                id,
            });
        }

        let listed: HashSet<_> = sessions.iter().map(|session| session.id.clone()).collect();
        self.tracker.retain(|id| listed.contains(id));
        self.terminals.retain(|id, _| listed.contains(id));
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
        let snapshot = Snapshot {
            taken_at: now,
            ready: true,
            sessions,
            machine: self.source.machine(),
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
            .then(|| claude_processes(&homes.claude).ok())
            .flatten();
        Scan {
            claude,
            table: self.source.list(),
            codex_cli: HashMap::new(),
            own_pid: self.own_pid,
            now,
        }
    }

    /// 会話が使用中かを確かめる材料。監視をオフにしたハーネスも調べる。
    pub fn running(&mut self, homes: &HarnessHomes) -> Running {
        Running {
            table: self.source.list(),
            claude: claude_processes(&homes.claude).ok(),
        }
    }

    pub fn list_processes(&mut self) -> Option<ProcessTable> {
        self.source.list()
    }

    /// T3 Code で、ハーネスのセッションに対応するスレッドを最後に見た時刻。
    pub fn t3_visited(&mut self, homes: &HarnessHomes, session_id: &str) -> Option<Millis> {
        let (_, thread) = self.t3.refresh(&homes.t3).thread_of(session_id)?;
        thread.visited_at
    }

    /// ハーネスのセッションが動いている、または最後に動いていた cmux の画面。
    pub fn cmux_surface(&mut self, homes: &HarnessHomes, session_id: &str) -> Option<CmuxSurface> {
        self.cmux.refresh(&homes.cmux).get(session_id).cloned()
    }

    /// ハーネスのセッションに対応する、T3 Code のスレッド ID。
    pub fn t3_thread(&mut self, homes: &HarnessHomes, session_id: &str) -> Option<String> {
        let (id, _) = self.t3.refresh(&homes.t3).thread_of(session_id)?;
        Some(id.to_owned())
    }

    /// T3 Code が作り、今も残っている作業ツリーと、そのスレッド名。
    pub fn t3_worktrees(&mut self, homes: &HarnessHomes) -> Vec<(PathBuf, Option<String>)> {
        let inside = homes.t3.join("worktrees");
        let mut found: HashMap<PathBuf, Option<String>> = HashMap::new();
        for thread in self.t3.refresh(&homes.t3).threads.values() {
            if let Some(path) = &thread.worktree
                && path.starts_with(&inside)
                && path.is_dir()
            {
                found.insert(path.clone(), thread.title.clone());
            }
        }
        found.into_iter().collect()
    }

    pub fn detected_homes(&self) -> &HarnessHomes {
        &self.detected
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
        let keep =
            |log: &LogFile| now - log.modified_at < LISTED_FOR || running.contains(log.stem());
        let mut found = Vec::new();
        for (harness, is_on) in [
            (Harness::ClaudeCode, settings.claude_code),
            (Harness::Codex, settings.codex),
            (Harness::Agy, settings.agy),
        ] {
            if is_on {
                found.extend(recent_logs(homes, harness, keep));
            }
        }

        let paths: HashSet<_> = found.iter().map(|log| log.path.clone()).collect();
        self.logs.retain(|path, _| paths.contains(path));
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

/// 動いているプロセスがどの端末の中にいるか。プロセスが分からなければ、外側が `None`
fn terminal_of(
    pid: Option<u32>,
    surface: Option<&CmuxSurface>,
    table: Option<&ProcessTable>,
) -> Option<Option<Origin>> {
    let table = table?;
    let process = table.get(pid?)?;
    // tmux の中などでは、親をたどっても cmux に着かない。
    let is_recorded = surface.is_some_and(|surface| {
        let started_at = surface.started_at();
        surface.pid == Some(process.pid)
            && started_at.is_none_or(|at| (process.started_at - at).abs() <= REUSED)
    });
    let is_cmux = |process: &ProcessInfo| {
        app_of(process).is_some_and(|app| {
            let name = app.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("cmux")
        })
    };
    // cmux の中で Herdr を開いたときなど、重なっていれば内側のものにする。
    let nearest = table.ancestors(process.pid).into_iter().find_map(|one| {
        if is_herdr(one) {
            return Some(Origin::Herdr);
        }
        is_cmux(one).then_some(Origin::Cmux)
    });
    Some(nearest.or(is_recorded.then_some(Origin::Cmux)))
}

fn session_key(harness: Harness, log: &LogFacts) -> String {
    format!("{}:{}", harness.key(), log.session_id)
}

fn title(harness: Harness, log: &LogFacts, names: &HashMap<String, String>) -> Option<String> {
    let named = match harness {
        Harness::ClaudeCode | Harness::Agy => log.title.clone(),
        Harness::Codex => names.get(&log.session_id).cloned(),
    };
    named
        .or_else(|| log.first_prompt.as_deref().and_then(first_line))
        .map(|title| shorten(&mask(&title)))
}

/// 今の処理で委譲した作業の進み具合と、委譲した側の作業名。
fn delegation(t3: &T3Data, thread: &str, started_at: Option<Millis>) -> Option<Delegation> {
    let children: Vec<_> = t3
        .children
        .get(thread)
        .into_iter()
        .flatten()
        .filter(|child| match (child.started_at, started_at) {
            (Some(child), Some(turn)) => child >= turn,
            _ => !child.done,
        })
        .collect();
    let parent = t3.threads.get(thread)?.parent.as_ref();
    let parent_title = parent
        .and_then(|parent| t3.threads.get(parent)?.title.as_deref())
        .and_then(first_line)
        .map(|title| shorten(&mask(&title)));
    if children.is_empty() && parent_title.is_none() {
        return None;
    }
    Some(Delegation {
        parent_title,
        children_done: children.iter().filter(|child| child.done).count(),
        children_total: children.len(),
    })
}

/// 終わった処理にかかった時間。処理の途中で答えを待っている間は `None`
fn duration(log: &LogFacts, status: Status, liveness: &Liveness) -> Option<Millis> {
    if status.is_processing() {
        return None;
    }
    let turn = log.turn.as_ref()?;
    let ended_at = match (&turn.ended, liveness) {
        (Some((at, _)), _) => *at,
        (None, Liveness::Ended { .. }) => log.last_io,
        _ => return None,
    };
    Some((ended_at - turn.started_at?).max(0))
}

/// この会話で正常に終わった処理の終了時刻。バックグラウンドのエージェントを待つ間は、まだ終わっていない。
fn finished_at(log: &LogFacts, status: Status) -> Option<Millis> {
    if log.end_is_copied {
        return None;
    }
    match log.turn.as_ref()?.ended.as_ref()? {
        (at, TurnEnd::Normal) if matches!(status, Status::Completed | Status::Waiting) => Some(*at),
        _ => None,
    }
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

fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// 秘密情報を伏せてから短くする。先に短くすると、途中で切れたトークンを見逃す。
fn clean(summary: Summary) -> Summary {
    let text = |text: String| shorten(&mask(&text));
    let call = |call: ToolCall| ToolCall {
        name: call.name,
        detail: call.detail.map(text),
    };
    match summary {
        Summary::Tool { call: tool } => Summary::Tool { call: call(tool) },
        Summary::Text { text: body } => Summary::Text { text: text(body) },
        Summary::Question { text: body } => Summary::Question {
            text: text(display_line(&body).unwrap_or(body)),
        },
        Summary::NoOutput { call: tool, since } => Summary::NoOutput {
            call: tool.map(call),
            since,
        },
        Summary::Interrupted { last } => Summary::Interrupted {
            last: last.map(call),
        },
        Summary::Orphan { mut leftovers } => {
            for leftover in &mut leftovers {
                leftover.command = text(std::mem::take(&mut leftover.command));
            }
            Summary::Orphan { leftovers }
        }
        other => other,
    }
}
