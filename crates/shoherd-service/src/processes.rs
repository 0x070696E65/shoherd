//! セッションとプロセスの対応、使用量、残った子プロセス。

use std::collections::{HashMap, HashSet};

use shoherd_adapters::{ClaudeProcess, ProcessInfo, ProcessTable, is_agy, is_codex, is_grok};
use shoherd_core::{
    Activity, Harness, Leftover, Liveness, LogFacts, Millis, Origin, ProcessFacts, ProcessState,
    ProcessView, TerminateBlock, TurnEnd,
};

/// 記録の時刻と起動時刻がこれ以上違えば、PID が使い回されたとみなす。
pub const REUSED: Millis = 30_000;
/// 起動した直後は、ログより記録が後に書かれることがある。
const RECORD_GRACE: Millis = 10_000;
/// 起動時刻は秒単位なので、ツール呼び出しとの照合に幅を持たせる。
const LAUNCH_SKEW: Millis = 3_000;

/// PID は使い回されるため、起動時刻と組にして覚える。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProcessId {
    pub pid: u32,
    pub started_at: Millis,
}

impl ProcessId {
    pub fn of(process: &ProcessInfo) -> Self {
        Self {
            pid: process.pid,
            started_at: process.started_at,
        }
    }

    /// 今も同じプロセスが動いていれば、その情報を返す。
    pub fn find(self, table: &ProcessTable) -> Option<&ProcessInfo> {
        table
            .get(self.pid)
            .filter(|process| process.started_at == self.started_at)
    }
}

/// 1回の監視で、全セッションに共通する材料。
pub struct Scan {
    /// プロセスの一覧を取れなければ `None`
    pub table: Option<ProcessTable>,
    /// `sessions/` を読めなければ `None`
    pub claude: Option<Vec<ClaudeProcess>>,
    /// Codex の CLI と対応するプロセス。キーはセッション ID
    pub codex_cli: HashMap<String, u32>,
    /// Codex のサーバーが答えた、会話ごとの、許可か答えを待っているか
    pub codex_asking: HashMap<String, bool>,
    pub own_pid: u32,
    pub now: Millis,
}

#[derive(Debug, Default)]
struct Tracked {
    roots: Vec<ProcessId>,
    /// ハーネスが属するプロセスグループ
    groups: HashSet<u32>,
    children: HashSet<ProcessId>,
    ended_at: Option<Millis>,
}

#[derive(Debug, Default)]
pub struct ProcessTracker {
    sessions: HashMap<String, Tracked>,
}

pub struct Attached {
    pub facts: ProcessFacts,
    pub view: ProcessView,
    /// 動いているハーネスの起動時刻
    pub started_at: Option<Millis>,
    /// 使用量に数えたプロセス。複数のセッションの合計で重複を除くために使う
    pub counted: Vec<u32>,
}

impl ProcessTracker {
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.sessions.retain(|id, _| keep(id));
    }

    /// 終了の対象。ハーネスを先頭に、覚えている子プロセスも含める。
    pub fn targets(&self, id: &str, table: &ProcessTable) -> Vec<ProcessId> {
        let Some(tracked) = self.sessions.get(id) else {
            return Vec::new();
        };
        let roots = tracked
            .roots
            .iter()
            .filter(|root| root.find(table).is_some());
        let mut targets: Vec<_> = roots.copied().collect();
        for process in family(tracked, table) {
            let id = ProcessId::of(process);
            if !targets.contains(&id) {
                targets.push(id);
            }
        }
        targets
    }

    pub fn attach(
        &mut self,
        id: &str,
        harness: Harness,
        origin: Origin,
        log: &LogFacts,
        scan: &Scan,
    ) -> Attached {
        let Some(table) = &scan.table else {
            return unknown();
        };
        match harness {
            Harness::ClaudeCode => {
                let Some(records) = &scan.claude else {
                    return unknown();
                };
                let records: Vec<_> = records
                    .iter()
                    .filter(|record| record.session_id == log.session_id)
                    .filter_map(|record| {
                        Some((record, ProcessId::of(recorded_process(record, table)?)))
                    })
                    .collect();
                // 状態が食い違うときは、待っているもの、処理中のものの順に選ぶ。
                let activity = records
                    .iter()
                    .filter_map(|(record, _)| record.activity)
                    .min_by_key(|activity| match activity {
                        Activity::Asking { .. } => 0,
                        Activity::Busy => 1,
                        Activity::Idle => 2,
                    });
                let roots = records.into_iter().map(|(_, root)| root).collect();
                self.own_process(id, roots, activity, log, table, scan)
            }
            Harness::Codex => {
                let activity = codex_activity(log, scan);
                if let Some(process) = scan
                    .codex_cli
                    .get(&log.session_id)
                    .and_then(|pid| table.get(*pid))
                {
                    let roots = vec![ProcessId::of(process)];
                    return self.own_process(id, roots, activity, log, table, scan);
                }
                if let Some(tracked) = self.sessions.get(id) {
                    if tracked.roots.iter().any(|root| root.find(table).is_some()) {
                        // `/new` などで、同じプロセスが別の会話に移ったかもしれない。
                        return unknown();
                    }
                    if tracked.ended_at.is_none_or(|at| log.last_io <= at) {
                        return self.own_process(id, Vec::new(), None, log, table, scan);
                    }
                    // 終わった後に書かれていれば、別のプロセスで再開している。
                    self.sessions.remove(id);
                }
                let mut attached = shared_codex(origin, log, table);
                attached.facts.activity = activity;
                attached
            }
            Harness::Agy | Harness::Grok => {
                let has = |process: &&ProcessInfo| process.conversations.contains(&log.session_id);
                let mut holders: Vec<_> = table.iter().filter(has).collect();
                // 同じ会話を2つのプロセスで開いても、監視のたびに選ぶものが変わらないようにする。
                holders.sort_by_key(|process| (process.started_at, process.pid));
                if let Some(server) = holders.iter().find(|process| serves_others(process)) {
                    return Attached {
                        started_at: holders.first().map(|process| process.started_at),
                        // 会話を開いているので、サーバーと違って動いていると言える。
                        ..shared(server, Liveness::Alive, table)
                    };
                }
                // 会話を開いたままにしないサーバーもあるかもしれない。
                let is_server = |process: &ProcessInfo| {
                    is_agy(process) && process.args.iter().any(|arg| arg == "acp")
                };
                if origin == Origin::T3Code && holders.is_empty() && table.iter().any(is_server) {
                    return unknown();
                }
                let roots = holders.into_iter().map(ProcessId::of).collect();
                self.own_process(id, roots, None, log, table, scan)
            }
        }
    }

    fn own_process(
        &mut self,
        id: &str,
        roots: Vec<ProcessId>,
        activity: Option<Activity>,
        log: &LogFacts,
        table: &ProcessTable,
        scan: &Scan,
    ) -> Attached {
        let tracked = self.sessions.entry(id.to_owned()).or_default();
        let alive = !roots.is_empty();
        let duplicated = roots.len() > 1;

        let liveness = if alive {
            for root in &roots {
                let children = table.descendants(root.pid, is_server);
                tracked
                    .children
                    .extend(children.into_iter().map(ProcessId::of));
            }
            let groups = roots.iter().filter_map(|root| root.find(table)?.group);
            tracked.groups = groups.collect();
            tracked.roots = roots;
            tracked.ended_at = None;
            Liveness::Alive
        } else if tracked.roots.is_empty() && scan.now - log.last_io < RECORD_GRACE {
            Liveness::Unknown
        } else {
            // 一度も見ていなければ、最後の入出力のあとに終わったとみなす。
            let was_seen = !tracked.roots.is_empty();
            let since =
                *tracked
                    .ended_at
                    .get_or_insert(if was_seen { scan.now } else { log.last_io });
            // `/clear` などで、同じプロセスが別のセッションに移ることがある。
            // 自分のものとして数えたり終了したりしないよう、対応を忘れる。
            if tracked.roots.iter().any(|root| root.find(table).is_some()) {
                tracked.roots.clear();
                tracked.children.clear();
            }
            Liveness::Ended { since }
        };
        tracked.children.retain(|child| child.find(table).is_some());

        let family = family(tracked, table);
        let roots: Vec<_> = tracked
            .roots
            .iter()
            .filter_map(|root| root.find(table))
            .collect();
        let counted: Vec<_> = roots.iter().chain(&family).copied().collect();
        // ShoHerd を起動したセッションを終わらせると、ShoHerd も終わってしまう。
        let is_own = counted.iter().any(|process| process.pid == scan.own_pid)
            || table
                .ancestors(scan.own_pid)
                .iter()
                .any(|ancestor| roots.iter().any(|root| root.pid == ancestor.pid));
        let blocked = if counted.is_empty() {
            Some(match liveness {
                Liveness::Unknown => TerminateBlock::Unknown,
                _ => TerminateBlock::Ended,
            })
        } else if is_own {
            Some(TerminateBlock::OwnAncestor)
        } else if duplicated {
            Some(TerminateBlock::Duplicated)
        } else {
            None
        };

        Attached {
            facts: ProcessFacts {
                liveness,
                activity,
                leftovers: leftovers(tracked, &family, log, alive),
            },
            view: ProcessView {
                state: match liveness {
                    Liveness::Alive => ProcessState::Alive,
                    Liveness::Ended { .. } => ProcessState::Ended,
                    Liveness::Unknown => ProcessState::Unknown,
                },
                pid: tracked.roots.first().filter(|_| alive).map(|root| root.pid),
                children: family.len(),
                cpu: (!counted.is_empty()).then(|| counted.iter().map(|p| p.cpu).sum()),
                memory: (!counted.is_empty()).then(|| counted.iter().map(|p| p.memory).sum()),
                blocked,
            },
            started_at: roots
                .iter()
                .map(|root| root.started_at)
                .min()
                .filter(|_| alive),
            counted: counted.iter().map(|process| process.pid).collect(),
        }
    }
}

/// 記録が指すプロセス。もう動いていないか、PID が使い回されていれば `None`
pub fn recorded_process<'a>(
    record: &ClaudeProcess,
    table: &'a ProcessTable,
) -> Option<&'a ProcessInfo> {
    table
        .get(record.pid)
        .filter(|process| (process.started_at - record.started_at).abs() <= REUSED)
}

/// ハーネスの今の子孫と、親が先に終わって残っているもの。
fn family<'a>(tracked: &Tracked, table: &'a ProcessTable) -> Vec<&'a ProcessInfo> {
    let mut found: Vec<&ProcessInfo> = Vec::new();
    let mut push = |process: &'a ProcessInfo| {
        let is_root = tracked.roots.iter().any(|root| root.pid == process.pid);
        if !is_root && !found.iter().any(|known| known.pid == process.pid) {
            found.push(process);
        }
    };
    for root in tracked.roots.iter().filter_map(|root| root.find(table)) {
        table
            .descendants(root.pid, is_server)
            .into_iter()
            .for_each(&mut push);
    }
    for child in tracked
        .children
        .iter()
        .filter_map(|child| child.find(table))
    {
        push(child);
        table
            .descendants(child.pid, is_server)
            .into_iter()
            .for_each(&mut push);
    }
    found
}

fn leftovers(
    tracked: &Tracked,
    family: &[&ProcessInfo],
    log: &LogFacts,
    alive: bool,
) -> Vec<Leftover> {
    let Some(turn) = &log.turn else {
        return Vec::new();
    };
    let interrupted = matches!(turn.ended, Some((_, TurnEnd::Interrupted)));
    // 停止操作かハーネスの終了のどちらかがなければ、動いていて当然の子プロセス。
    let (Some(turn_started), true) = (turn.started_at, interrupted || !alive) else {
        return Vec::new();
    };
    let mut leftovers: Vec<_> = family
        .iter()
        .filter(|process| process.started_at + 1000 > turn_started)
        // MCP サーバーなどはハーネスと同じグループにいる。
        .filter(|process| {
            process
                .group
                .is_none_or(|group| !tracked.groups.contains(&group))
        })
        .filter(|process| !process.args.iter().any(|arg| arg.contains("fsmonitor")))
        .filter(|process| {
            let launched_in_background = log
                .background_commands
                .iter()
                .any(|at| (process.started_at - at).abs() <= LAUNCH_SKEW);
            !(alive && launched_in_background)
        })
        .map(|process| Leftover {
            pid: process.pid,
            command: process.command(),
        })
        .collect();
    leftovers.sort_by_key(|leftover| leftover.pid);
    leftovers
}

/// Codex は、許可を求めたことをログに書かない。サーバーに聞けた会話のほかは、許可の要るコマンドを
/// 呼んだのに、まだ何も動いていないことから決める。
fn codex_activity(log: &LogFacts, scan: &Scan) -> Option<Activity> {
    const ASKING: Activity = Activity::Asking { since: None };
    if let Some(is_asking) = scan.codex_asking.get(&log.session_id) {
        return is_asking.then_some(ASKING);
    }
    let table = scan.table.as_ref()?;
    let tool = log.pending.last().filter(|tool| tool.needs_approval)?;
    let has_started = |process: &ProcessInfo| {
        // ほかの会話のコマンドかもしれないが、迷えば待っていないとみなす。
        process.started_at + LAUNCH_SKEW >= tool.started_at
            && table.ancestors(process.pid).into_iter().any(is_codex)
    };
    let is_late = scan.now - tool.started_at >= LAUNCH_SKEW;
    (is_late && !table.iter().any(has_started)).then_some(ASKING)
}

/// 多数のスレッドが共有する Codex のサーバー。
pub fn is_server(process: &ProcessInfo) -> bool {
    process.args.iter().any(|arg| arg == "app-server")
}

/// agy か Grok の会話を、ほかの会話やほかのアプリと一緒に動かしているプロセスか。
///
/// ターミナルで1つの会話だけを開いている CLI のほかは、すべてこれに当たる。
fn serves_others(process: &ProcessInfo) -> bool {
    let is_shared = if is_grok(process) {
        // オプションの後にも書ける。
        let shares = |arg: &String| matches!(arg.as_str(), "agent" | "leader");
        process.args.iter().skip(1).any(shares)
    } else {
        let shares = |arg: &String| matches!(arg.as_str(), "acp" | "--hub" | "--server");
        process.name != "agy" || process.args.iter().any(shares)
    };
    is_shared || process.conversations.len() > 1
}

/// Claude のデスクトップアプリから始めたセッションか。
///
/// アプリの多くのセッションはクラウドで動き、この PC に記録を残さない。一部だけを見せないよう、対象にしない。
pub fn is_from_claude_app(log: &LogFacts) -> bool {
    log.launcher.as_deref() == Some("claude-desktop")
}

pub fn origin_of(log: &LogFacts) -> Origin {
    match log.launcher.as_deref().unwrap_or_default() {
        "cli" | "sdk-cli" => Origin::ClaudeCli,
        "claude-vscode" | "codex_vscode" => Origin::VsCode,
        "antigravity-cli" => Origin::AgyCli,
        "antigravity" => Origin::Antigravity,
        "grok" => Origin::GrokCli,
        "codex-tui" | "codex_exec" | "codex_cli_rs" => Origin::CodexCli,
        "Codex Desktop" => Origin::ChatGpt,
        "t3-code" | "T3 Code" | "antigravity-acp" => Origin::T3Code,
        "orca" | "orca_desktop" => Origin::Orca,
        _ => Origin::Unknown,
    }
}

fn shared_codex(origin: Origin, log: &LogFacts, table: &ProcessTable) -> Attached {
    let candidates: Vec<_> = table
        .iter()
        .filter(|process| is_codex(process) && process.started_at <= log.last_io)
        .collect();
    if candidates.is_empty() {
        let mut attached = unknown();
        attached.facts.liveness = Liveness::Ended { since: log.last_io };
        attached.view.state = ProcessState::Ended;
        attached.view.blocked = Some(TerminateBlock::Ended);
        return attached;
    }

    let mut servers: Vec<_> = candidates
        .into_iter()
        .filter(|process| is_server(process) && belongs_to(process, origin, table))
        .collect();
    // ChatGPT では、同梱の補助アプリも自分のサーバーを動かす。会話を開いているほうを選ぶ。
    if servers.len() > 1 {
        servers.retain(|server| server.conversations.contains(&log.session_id));
    }
    let [server] = servers[..] else {
        return unknown();
    };
    // サーバーが動いていても、そのスレッドが動いているとは限らない。
    shared(server, Liveness::Unknown, table)
}

/// 終わらせると、ほかの会話も止まるプロセス。使用量は全体の値になる。
fn shared(server: &ProcessInfo, liveness: Liveness, table: &ProcessTable) -> Attached {
    let mut counted = vec![server];
    counted.extend(table.descendants(server.pid, |_| false));
    Attached {
        facts: ProcessFacts {
            liveness,
            ..ProcessFacts::default()
        },
        view: ProcessView {
            state: ProcessState::Shared,
            pid: Some(server.pid),
            children: counted.len() - 1,
            cpu: Some(counted.iter().map(|process| process.cpu).sum()),
            memory: Some(counted.iter().map(|process| process.memory).sum()),
            blocked: Some(TerminateBlock::Shared),
        },
        started_at: None,
        counted: counted.iter().map(|process| process.pid).collect(),
    }
}

/// 起動元のアプリから動いているサーバーか。
fn belongs_to(process: &ProcessInfo, origin: Origin, table: &ProcessTable) -> bool {
    let marks: &[&str] = match origin {
        Origin::T3Code => &["T3 Code", "t3code", "t3-code"],
        Origin::ChatGpt => &["ChatGPT", "Codex.app"],
        Origin::VsCode => &[
            "Visual Studio Code",
            "Code Helper",
            ".vscode",
            "vscode-server",
        ],
        Origin::Orca => &["Orca", "orca"],
        _ => return false,
    };
    std::iter::once(process)
        .chain(table.ancestors(process.pid))
        .filter_map(|process| process.args.first())
        .any(|program| marks.iter().any(|mark| program.contains(mark)))
}

fn unknown() -> Attached {
    Attached {
        facts: ProcessFacts::default(),
        view: ProcessView {
            state: ProcessState::Unknown,
            pid: None,
            children: 0,
            cpu: None,
            memory: None,
            blocked: Some(TerminateBlock::Unknown),
        },
        started_at: None,
        counted: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shoherd_core::{PendingTool, ToolCall, Turn};

    const NOW: Millis = 1_000_000;

    fn process(
        pid: u32,
        parent: u32,
        group: u32,
        started_at: Millis,
        command: &str,
    ) -> ProcessInfo {
        let args: Vec<_> = command.split(' ').map(str::to_owned).collect();
        ProcessInfo {
            pid,
            parent: Some(parent),
            group: Some(group),
            started_at,
            name: args[0].clone(),
            args,
            cwd: Some("/w".into()),
            cpu: 10.0,
            memory: 100,
            conversations: Vec::new(),
        }
    }

    fn harness() -> ProcessInfo {
        process(10, 1, 10, 1_000, "claude")
    }

    fn log(ended: Option<(Millis, TurnEnd)>) -> LogFacts {
        LogFacts {
            session_id: "s".into(),
            cwd: Some("/w".into()),
            turn: Some(Turn {
                started_at: Some(50_000),
                ended,
            }),
            last_io: 60_000,
            ..LogFacts::default()
        }
    }

    fn record(pid: u32) -> ClaudeProcess {
        ClaudeProcess {
            pid,
            session_id: "s".into(),
            started_at: 1_900,
            activity: Some(Activity::Busy),
        }
    }

    fn attach(
        tracker: &mut ProcessTracker,
        log: &LogFacts,
        table: &ProcessTable,
        records: &[ClaudeProcess],
        own_pid: u32,
    ) -> Attached {
        let scan = Scan {
            table: Some(table.clone()),
            claude: Some(records.to_vec()),
            codex_cli: HashMap::new(),
            codex_asking: HashMap::new(),
            own_pid,
            now: NOW,
        };
        tracker.attach(
            "claude-code:s",
            Harness::ClaudeCode,
            Origin::ClaudeCli,
            log,
            &scan,
        )
    }

    fn pids(attached: &Attached) -> Vec<u32> {
        attached
            .facts
            .leftovers
            .iter()
            .map(|left| left.pid)
            .collect()
    }

    #[test]
    fn codex_waits_for_permission_until_the_command_starts() {
        let mut log = log(None);
        log.pending = vec![PendingTool {
            id: "c1".into(),
            call: ToolCall {
                name: "Shell".into(),
                detail: Some("pnpm publish".into()),
            },
            started_at: NOW - 60_000,
            timeout: None,
            question: None,
            needs_approval: true,
        }];
        let server = process(17, 1, 17, 55_000, "codex app-server");
        let tool_server = process(18, 17, 17, 56_000, "node mcp.js");
        let command = process(19, 17, 19, NOW - 40_000, "pnpm publish");
        let activity = |log: &LogFacts, processes: &[&ProcessInfo], answer: Option<bool>| {
            let scan = Scan {
                table: Some(ProcessTable::new(processes.iter().copied().cloned())),
                claude: None,
                codex_cli: HashMap::new(),
                codex_asking: answer
                    .map(|one| ("s".to_owned(), one))
                    .into_iter()
                    .collect(),
                own_pid: 1,
                now: NOW,
            };
            codex_activity(log, &scan)
        };
        let asking = Some(Activity::Asking { since: None });
        assert_eq!(activity(&log, &[&server, &tool_server], None), asking);
        let started = [&server, &tool_server, &command];
        assert_eq!(activity(&log, &started, None), None);
        // サーバーが答えたときは、それに従う。
        assert_eq!(activity(&log, &started, Some(true)), asking);
        assert_eq!(activity(&log, &[&server], Some(false)), None);

        log.pending[0].needs_approval = false;
        assert_eq!(activity(&log, &[&server], None), None);
    }

    #[test]
    fn usage_includes_children() {
        let table = ProcessTable::new([
            harness(),
            process(11, 10, 11, 55_000, "zsh"),
            process(12, 11, 11, 55_000, "node test"),
            process(99, 1, 99, 0, "other"),
        ]);
        let attached = attach(
            &mut ProcessTracker::default(),
            &log(None),
            &table,
            &[record(10)],
            0,
        );
        assert_eq!(attached.view.pid, Some(10));
        assert_eq!(attached.view.children, 2);
        assert_eq!(attached.view.cpu, Some(30.0));
        assert_eq!(attached.view.memory, Some(300));
        assert_eq!(attached.view.blocked, None);
        assert_eq!(attached.facts.liveness, Liveness::Alive);
    }

    #[test]
    fn reused_or_missing_pid_means_the_harness_ended() {
        let reused = ProcessTable::new([process(10, 1, 10, 500_000, "vim")]);
        for table in [reused, ProcessTable::default()] {
            let attached = attach(
                &mut ProcessTracker::default(),
                &log(None),
                &table,
                &[record(10)],
                0,
            );
            assert_eq!(attached.facts.liveness, Liveness::Ended { since: 60_000 });
            assert_eq!(attached.view.blocked, Some(TerminateBlock::Ended));
        }
    }

    #[test]
    fn a_process_that_serves_other_conversations_is_never_a_target() {
        let holder = |command: &str, conversations: &[&str]| ProcessInfo {
            conversations: conversations.iter().map(|id| (*id).to_owned()).collect(),
            ..process(10, 1, 10, 1_000, command)
        };
        let attached = |process: ProcessInfo| {
            let scan = Scan {
                table: Some(ProcessTable::new([process])),
                claude: None,
                codex_cli: HashMap::new(),
                codex_asking: HashMap::new(),
                own_pid: 0,
                now: NOW,
            };
            let mut tracker = ProcessTracker::default();
            tracker.attach("agy:s", Harness::Agy, Origin::AgyCli, &log(None), &scan)
        };
        for own in [holder("agy -c", &["s"]), holder("grok -r s", &["s"])] {
            let own = attached(own);
            assert_eq!((own.view.pid, own.view.blocked), (Some(10), None));
        }
        for shared in [
            holder("grok", &["s", "other"]),
            holder("grok agent stdio", &["s"]),
            holder("grok -m model agent stdio", &["s"]),
            holder("agy", &["s", "other"]),
            holder("agy acp", &["s"]),
            holder("language_server", &["s"]),
        ] {
            let attached = attached(shared);
            assert_eq!(attached.view.state, ProcessState::Shared);
            assert_eq!(attached.view.blocked, Some(TerminateBlock::Shared));
            assert_eq!(attached.facts.liveness, Liveness::Alive);
        }
        // 会話を開いていないもの（更新を調べるだけのプロセスなど）は数えない。
        let updater = attached(holder("agy --bg-updater", &[]));
        assert_eq!(updater.view.state, ProcessState::Ended);
    }

    #[test]
    fn a_brand_new_session_without_a_record_is_unknown() {
        let mut log = log(None);
        log.last_io = NOW - 1_000;
        let attached = attach(
            &mut ProcessTracker::default(),
            &log,
            &ProcessTable::default(),
            &[],
            0,
        );
        assert_eq!(attached.facts.liveness, Liveness::Unknown);
    }

    #[test]
    fn unreadable_sources_are_unknown() {
        let table = ProcessTable::new([harness()]);
        for (table, claude) in [(None, Some(Vec::new())), (Some(table), None)] {
            let scan = Scan {
                table,
                claude,
                codex_cli: HashMap::new(),
                codex_asking: HashMap::new(),
                own_pid: 0,
                now: NOW,
            };
            let attached = ProcessTracker::default().attach(
                "claude-code:s",
                Harness::ClaudeCode,
                Origin::ClaudeCli,
                &log(None),
                &scan,
            );
            assert_eq!(attached.facts.liveness, Liveness::Unknown);
            assert_eq!(attached.view.blocked, Some(TerminateBlock::Unknown));
        }
    }

    #[test]
    fn leftovers_are_tool_processes_of_the_stopped_turn() {
        let mut log = log(Some((70_000, TurnEnd::Interrupted)));
        log.background_commands = vec![58_500];
        let table = ProcessTable::new([
            harness(),
            process(11, 10, 11, 55_000, "zsh"),
            process(12, 11, 11, 55_000, "node test"),
            process(13, 10, 10, 55_000, "node mcp"),
            process(14, 10, 14, 2_000, "node old"),
            process(15, 10, 15, 56_000, "git fsmonitor--daemon"),
            process(16, 10, 16, 58_000, "pnpm dev"),
            process(17, 10, 17, 55_000, "codex app-server"),
            process(18, 17, 18, 55_000, "node worker"),
        ]);
        let mut tracker = ProcessTracker::default();
        let attached = attach(&mut tracker, &log, &table, &[record(10)], 0);
        assert_eq!(pids(&attached), [11, 12]);

        // 正常に終わった処理では、何が動いていても残留にしない。
        log.turn.as_mut().unwrap().ended = Some((70_000, TurnEnd::Normal));
        let attached = attach(&mut tracker, &log, &table, &[record(10)], 0);
        assert!(pids(&attached).is_empty());
    }

    #[test]
    fn children_are_remembered_after_the_harness_exits() {
        let log = log(None);
        let mut tracker = ProcessTracker::default();
        let before = ProcessTable::new([harness(), process(11, 10, 11, 55_000, "node test")]);
        attach(&mut tracker, &log, &before, &[record(10)], 0);

        // 親が終わると、残った子の親は PID 1 に変わる。
        let after = ProcessTable::new([process(11, 1, 11, 55_000, "node test")]);
        let attached = attach(&mut tracker, &log, &after, &[], 0);
        assert_eq!(attached.facts.liveness, Liveness::Ended { since: NOW });
        assert_eq!(pids(&attached), [11]);
        assert_eq!(attached.view.state, ProcessState::Ended);
        assert_eq!(attached.view.memory, Some(100));
        assert_eq!(attached.view.blocked, None);
        let targets = tracker.targets("claude-code:s", &after);
        assert_eq!(
            targets,
            [ProcessId {
                pid: 11,
                started_at: 55_000
            }]
        );

        // 同じ PID でも、起動時刻が違えば別のプロセス。
        let reused = ProcessTable::new([process(11, 1, 11, 90_000, "vim")]);
        assert!(tracker.targets("claude-code:s", &reused).is_empty());
    }

    #[test]
    fn a_process_that_moved_to_another_session_is_let_go() {
        let table = ProcessTable::new([harness(), process(11, 10, 11, 55_000, "zsh")]);
        let mut tracker = ProcessTracker::default();
        attach(&mut tracker, &log(None), &table, &[record(10)], 0);

        let mut moved = record(10);
        moved.session_id = "next".into();
        for _ in 0..2 {
            let attached = attach(
                &mut tracker,
                &log(None),
                &table,
                std::slice::from_ref(&moved),
                0,
            );
            assert_eq!(attached.facts.liveness, Liveness::Ended { since: NOW });
            assert_eq!(attached.view.blocked, Some(TerminateBlock::Ended));
            assert!(tracker.targets("claude-code:s", &table).is_empty());
        }
    }

    #[test]
    fn targets_start_with_the_harness_and_skip_servers() {
        let table = ProcessTable::new([
            process(5, 10, 5, 55_000, "node test"),
            harness(),
            process(17, 10, 17, 55_000, "codex app-server"),
        ]);
        let mut tracker = ProcessTracker::default();
        attach(&mut tracker, &log(None), &table, &[record(10)], 0);
        let targets: Vec<_> = tracker
            .targets("claude-code:s", &table)
            .iter()
            .map(|id| id.pid)
            .collect();
        assert_eq!(targets, [10, 5]);
    }

    #[test]
    fn sessions_that_must_not_be_terminated_are_blocked() {
        let table = ProcessTable::new([
            harness(),
            process(11, 10, 11, 55_000, "zsh"),
            process(12, 11, 11, 55_000, "shoherd watch"),
            process(20, 1, 20, 1_000, "claude"),
        ]);
        let own = attach(
            &mut ProcessTracker::default(),
            &log(None),
            &table,
            &[record(10)],
            12,
        );
        assert_eq!(own.view.blocked, Some(TerminateBlock::OwnAncestor));
        let two = attach(
            &mut ProcessTracker::default(),
            &log(None),
            &table,
            &[record(10), record(20)],
            0,
        );
        assert_eq!(two.view.blocked, Some(TerminateBlock::Duplicated));
    }

    #[test]
    fn codex_server_is_shared_and_never_terminable() {
        let table = ProcessTable::new([
            process(40, 1, 40, 0, "/Applications/T3Code.app/T3 Code"),
            ProcessInfo {
                args: vec!["/Applications/T3 Code.app/Contents/MacOS/T3 Code".into()],
                ..process(40, 1, 40, 0, "t3")
            },
            process(41, 40, 41, 1_000, "codex app-server"),
        ]);
        let attached = shared_codex(Origin::T3Code, &log(None), &table);
        assert_eq!(attached.view.state, ProcessState::Shared);
        assert_eq!(attached.view.pid, Some(41));
        assert_eq!(attached.view.blocked, Some(TerminateBlock::Shared));

        let other = shared_codex(Origin::ChatGpt, &log(None), &table);
        assert_eq!(other.view.state, ProcessState::Unknown);

        let newer = ProcessTable::new([process(41, 1, 41, 90_000, "codex app-server")]);
        let ended = shared_codex(Origin::T3Code, &log(None), &newer);
        assert_eq!(ended.facts.liveness, Liveness::Ended { since: 60_000 });
    }

    #[test]
    fn the_codex_server_that_opened_the_conversation_is_chosen_among_several() {
        let app = |pid, parent, path: &str| ProcessInfo {
            args: vec![format!("/Applications/ChatGPT.app/Contents/{path}")],
            ..process(pid, parent, pid, 0, "app")
        };
        let server = |pid, parent, conversations: &[&str]| ProcessInfo {
            conversations: conversations.iter().map(|id| (*id).to_owned()).collect(),
            ..process(pid, parent, pid, 1_000, "codex app-server")
        };
        let chosen = |main: &[&str], helper: &[&str]| {
            let table = ProcessTable::new([
                app(40, 1, "MacOS/ChatGPT"),
                app(50, 40, "Resources/Spot.app/Contents/MacOS/Spot"),
                server(41, 40, main),
                server(51, 50, helper),
            ]);
            let attached = shared_codex(Origin::ChatGpt, &log(None), &table);
            (attached.view.state, attached.view.pid)
        };
        assert_eq!(
            chosen(&["other", "s"], &[]),
            (ProcessState::Shared, Some(41))
        );
        assert_eq!(chosen(&["other"], &["s"]), (ProcessState::Shared, Some(51)));
        // どちらも開いていないか、両方が開いていれば、選べない。
        assert_eq!(chosen(&["other"], &[]), (ProcessState::Unknown, None));
        assert_eq!(chosen(&["s"], &["s"]), (ProcessState::Unknown, None));
    }
}
