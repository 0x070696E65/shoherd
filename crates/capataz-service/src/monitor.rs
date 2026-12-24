//! 定期監視。ログ、プロセス、設定から `Snapshot` を作る。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use capataz_adapters::git::{name_of, worktree_of};
use capataz_adapters::{
    HarnessHomes, LogFile, LogTail, ProcessSource, ProcessTable, claude_processes,
    codex_thread_names, recent_logs,
};
use capataz_core::{
    Alert, AlertTracker, Harness, Liveness, LogFacts, Millis, Origin, Session, Snapshot, Status,
    Summary, TerminateBlock, ToolCall, TurnEnd, display_line, judge, mask,
};

use crate::processes::{ProcessId, ProcessTracker, Scan, match_codex_cli};
use crate::settings::Store;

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

pub struct Monitor {
    detected: HarnessHomes,
    source: Box<dyn ProcessSource>,
    own_pid: u32,
    logs: HashMap<PathBuf, Watched>,
    names: ThreadNames,
    tracker: ProcessTracker,
    alerts: AlertTracker,
    table: Option<ProcessTable>,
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
            alerts: AlertTracker::default(),
            table: None,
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
        let claude = settings
            .claude_code
            .then(|| claude_processes(&homes.claude).ok())
            .flatten();
        let running: HashSet<_> = claude
            .iter()
            .flatten()
            .map(|process| process.session_id.clone())
            .collect();
        self.read_logs(&homes, settings.claude_code, settings.codex, &running, now);
        self.names.refresh(&homes.codex);
        self.table = self.source.list();

        let codex_cli = self.table.as_ref().map_or_else(HashMap::new, |table| {
            let logs = self.logs.values().map(|watched| watched.tail.facts());
            match_codex_cli(table, logs.map(|log| (origin_of(log), log)))
        });
        let scan = Scan {
            table: self.table.as_ref(),
            claude: claude.as_deref(),
            codex_cli: &codex_cli,
            own_pid: self.own_pid,
            now,
        };

        let mut sessions = Vec::new();
        let mut edited = HashMap::new();
        for watched in self.logs.values() {
            let harness = watched.tail.harness();
            let mut log = watched.tail.facts().clone();
            if log.is_subagent || log.session_id.is_empty() {
                continue;
            }
            // 親が待っている間も、サブエージェントが書いていれば進んでいる。
            let is_open = log.turn.as_ref().is_some_and(|turn| turn.ended.is_none())
                || !log.background_agents.is_empty();
            if let Some(at) = watched.subagent_at.filter(|_| is_open) {
                log.last_io = log.last_io.max(at);
            }

            let id = format!("{}:{}", harness.key(), log.session_id);
            let excluded = store.excluded().contains(&id);
            let mut origin = origin_of(&log);
            if origin == Origin::T3Code && !settings.t3_code {
                origin = Origin::Unknown;
            }
            let attached = self.tracker.attach(&id, harness, origin, &log, &scan);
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

            sessions.push(Session {
                harness,
                origin,
                title: self.title(harness, &log),
                status,
                summary: clean(summary),
                last_io: log.last_io,
                turn_started_at: started_at.filter(|_| status.is_processing()),
                finished_at: finished_at(&log, status),
                last_duration: duration(&log, status, &attached.facts.liveness),
                context_tokens: log.context_tokens,
                usage: log.usage.clone(),
                worktree: place.map(|worktree| worktree.root),
                cwd: log.cwd.clone(),
                project,
                process,
                conflicts: Vec::new(),
                delegation: None,
                excluded,
                session_id: log.session_id,
                id,
            });
        }

        let listed: HashSet<_> = sessions.iter().map(|session| session.id.clone()).collect();
        self.tracker.retain(|id| listed.contains(id));
        add_conflicts(&mut sessions, &edited);
        sessions.sort_by(|a, b| b.last_io.cmp(&a.last_io).then_with(|| a.id.cmp(&b.id)));

        // 終了の途中では、ハーネスが先に消えて一時的に「中断」になる。
        let settled: Vec<_> = sessions
            .iter()
            .filter(|session| !self.terminating.contains(&session.id))
            .cloned()
            .collect();
        let alerts = self.alerts.update(&settled, settings.repeat_after(), now);
        let snapshot = Snapshot {
            taken_at: now,
            ready: true,
            sessions,
            machine: self.source.machine(),
        };
        (snapshot, alerts)
    }

    /// 終了の途中の印。付いている間は通知せず、二重に終了させない。
    pub fn set_terminating(&mut self, id: &str, terminating: bool) {
        if terminating {
            self.terminating.insert(id.to_owned());
        } else {
            self.terminating.remove(id);
        }
    }

    /// 終了の対象を、今のプロセスの一覧から決め直す。
    pub fn terminate_targets(&mut self, id: &str) -> Vec<ProcessId> {
        self.table = self.source.list();
        self.table
            .as_ref()
            .map_or_else(Vec::new, |table| self.tracker.targets(id, table))
    }

    pub fn processes(&self) -> Option<&ProcessTable> {
        self.table.as_ref()
    }

    fn read_logs(
        &mut self,
        homes: &HarnessHomes,
        claude: bool,
        codex: bool,
        running: &HashSet<String>,
        now: Millis,
    ) {
        let keep = |log: &LogFile| {
            let newest = log.modified_at.max(log.subagent_at.unwrap_or(0));
            now - newest < LISTED_FOR || running.contains(log.stem())
        };
        let mut found = Vec::new();
        if claude {
            found.extend(recent_logs(homes, Harness::ClaudeCode, keep));
        }
        if codex {
            found.extend(recent_logs(homes, Harness::Codex, keep));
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

    fn title(&self, harness: Harness, log: &LogFacts) -> Option<String> {
        let named = match harness {
            Harness::ClaudeCode => log.title.clone(),
            Harness::Codex => self.names.names.get(&log.session_id).cloned(),
        };
        named
            .or_else(|| log.first_prompt.as_deref().and_then(first_line))
            .map(|title| shorten(&mask(&title)))
    }
}

fn origin_of(log: &LogFacts) -> Origin {
    match log.launcher.as_deref().unwrap_or_default() {
        "cli" | "sdk-cli" => Origin::ClaudeCli,
        "claude-desktop" => Origin::ClaudeDesktop,
        "claude-vscode" | "codex_vscode" => Origin::VsCode,
        "codex-tui" | "codex_exec" | "codex_cli_rs" => Origin::CodexCli,
        "Codex Desktop" => Origin::ChatGpt,
        "t3-code" | "T3 Code" => Origin::T3Code,
        "orca" | "orca_desktop" => Origin::Orca,
        _ => Origin::Unknown,
    }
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

/// 正常に終わった処理の終了時刻。バックグラウンドのエージェントを待つ間は、まだ終わっていない。
fn finished_at(log: &LogFacts, status: Status) -> Option<Millis> {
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
