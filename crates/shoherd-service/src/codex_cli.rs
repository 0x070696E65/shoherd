//! Codex の CLI のプロセスと会話の対応。
//!
//! 会話ログを開いているプロセスがあれば、それが動かしている。古い版のように開いていなければ、時刻と
//! 引数から決める。取り違えると別の会話を終了させてしまうので、少しでも迷えば対応させない。
//! 規則と仮定は specs/CodexMatch.tla
//!
//! 新しい版では、画面とは別の共有サーバーが会話を動かす。その会話では、ここで決めるのは画面だけで、
//! 終了の対象にはしない（processes.rs）。

use std::collections::HashMap;
use std::path::PathBuf;

use shoherd_adapters::{ProcessInfo, ProcessTable, is_codex};
use shoherd_core::{LogFacts, Millis, Origin};

use crate::processes::{ProcessId, origin_of};
use crate::settings::LISTED_AT_MOST;

/// 起動してから最初の会話を作るまでの時間。
const STARTUP: Millis = 10_000;
/// これ以上監視が途切れたら、その間に起動して終わったプロセスを見落としたかもしれない。
const GAP: Millis = 60_000;
#[derive(Debug)]
struct Known {
    cwd: Option<PathBuf>,
    is_exec: bool,
    args: Vec<String>,
    /// 会話ログを開いている会話
    open: Vec<String>,
    /// 最後に動いているのを見た時刻
    seen_at: Millis,
    /// 終わったと気付いた時刻
    gone_at: Option<Millis>,
}

#[derive(Debug, Default)]
pub struct CodexCli {
    known: HashMap<ProcessId, Known>,
    /// 途切れずに監視している期間
    watching: Option<(Millis, Millis)>,
}

impl CodexCli {
    /// 動いている CLI を覚え、会話 ID ごとに対応する PID を返す。
    pub fn update<'a>(
        &mut self,
        table: &ProcessTable,
        logs: impl Iterator<Item = &'a LogFacts>,
        now: Millis,
    ) -> HashMap<String, u32> {
        self.observe(table, now);
        let logs: Vec<_> = logs
            .filter(|log| origin_of(log) == Origin::CodexCli && !log.is_subagent)
            .collect();
        let live = self.known.iter().filter(|(_, known)| known.is_live());
        live.filter_map(|(process, known)| {
            let log = self.current(*process, known, &logs)?;
            Some((log.session_id.clone(), process.pid))
        })
        .collect()
    }

    fn observe(&mut self, table: &ProcessTable, now: Millis) {
        let since = match self.watching {
            Some((since, last)) if now - last <= GAP => since,
            _ => now,
        };
        self.watching = Some((since, now));

        for (process, known) in &mut self.known {
            if known.is_live() && process.find(table).is_none() {
                known.gone_at = Some(now);
                // 使うのは動いている間だけ。`codex exec` では、頼んだ文がすべて入っている。
                known.args = Vec::new();
                known.open = Vec::new();
            }
        }
        for process in table.iter() {
            if let Some(is_exec) = cli_kind(process) {
                let known = Known {
                    cwd: process.cwd.clone(),
                    is_exec,
                    args: process.args.clone(),
                    open: process.conversations.clone(),
                    seen_at: now,
                    gone_at: None,
                };
                self.known.insert(ProcessId::of(process), known);
            }
        }
        self.known
            .retain(|_, known| known.gone_at.is_none_or(|at| now - at < LISTED_AT_MOST));
    }

    /// `process` が最後に書いた会話。
    fn current<'a>(
        &self,
        process: ProcessId,
        known: &Known,
        logs: &[&'a LogFacts],
    ) -> Option<&'a LogFacts> {
        // 開いているログが1つだけなら、ほかの会話の持ち主が分からなくてもよい。
        if let [open] = &known.open[..]
            && let Some(log) = logs.iter().find(|log| log.session_id == *open)
            && self.owners(log)[..] == [process]
        {
            return Some(log);
        }
        let touched: Vec<_> = logs
            .iter()
            .filter(|log| is_exec(log) == known.is_exec && log.last_io >= process.started_at)
            .map(|log| (*log, self.owners(log)))
            .filter(|(log, owners)| !self.is_past(log, owners))
            .collect();
        // 持ち主の分からない会話が1つでもあれば、このプロセスが開いたものかもしれない。
        let is_clear = touched.iter().all(|(log, owners)| match owners[..] {
            [owner] => self.known[&owner].is_live() && self.is_trusted(owner, log),
            _ => false,
        });
        let mine = touched
            .iter()
            .filter(|(_, owners)| owners[..] == [process])
            .map(|(log, _)| *log);
        mine.max_by_key(|log| log.last_io).filter(|_| is_clear)
    }

    /// その会話のログを開いているプロセス。なければ、会話を作れたか、引数で開いたプロセス。
    fn owners(&self, log: &LogFacts) -> Vec<ProcessId> {
        let holders = self.known.iter().filter(|(_, known)| known.has_open(log));
        let holders: Vec<_> = holders.map(|(process, _)| *process).collect();
        if !holders.is_empty() {
            return holders;
        }
        let same_kind = self
            .known
            .iter()
            .filter(|(_, known)| known.is_exec == is_exec(log));
        let (mut hinted, mut creators) = (Vec::new(), Vec::new());
        for (process, known) in same_kind {
            if known.is_live() && known.has_id(log) {
                hinted.push(*process);
            } else if known.cwd == log.cwd
                && log.created_at.is_some_and(|at| {
                    process.started_at <= at && known.gone_at.is_none_or(|gone| at <= gone)
                })
            {
                creators.push(*process);
            }
        }
        if !hinted.is_empty() {
            creators.retain(|process| self.known[process].is_live());
        }
        hinted.extend(creators);
        hinted
    }

    /// 監視が見落としたプロセスのものではないと言えるか。
    fn is_trusted(&self, process: ProcessId, log: &LogFacts) -> bool {
        let known = &self.known[&process];
        known.has_open(log)
            || known.has_id(log)
            || log.created_at.is_some_and(|at| {
                at - process.started_at <= STARTUP
                    || self.watching.is_some_and(|(since, _)| at > since)
            })
    }

    /// 終わったプロセスが、動いていたときに書いたものか。
    fn is_past(&self, log: &LogFacts, owners: &[ProcessId]) -> bool {
        matches!(owners, [owner] if {
            let known = &self.known[owner];
            !known.is_live() && log.last_io < known.seen_at
        })
    }
}

impl Known {
    fn is_live(&self) -> bool {
        self.gone_at.is_none()
    }

    fn has_open(&self, log: &LogFacts) -> bool {
        self.open.contains(&log.session_id)
    }

    fn has_id(&self, log: &LogFacts) -> bool {
        self.args.contains(&log.session_id)
    }
}

/// 会話を動かす CLI なら、`codex exec` かどうかを返す。サーバーなどは `None`
fn cli_kind(process: &ProcessInfo) -> Option<bool> {
    const SERVERS: [&str; 4] = ["app-server", "mcp-server", "mcp", "exec-server"];
    let has = |names: &[&str]| process.args.iter().any(|arg| names.contains(&arg.as_str()));
    (is_codex(process) && !has(&SERVERS)).then(|| has(&["exec", "e"]))
}

pub fn is_cli(process: &ProcessInfo) -> bool {
    cli_kind(process).is_some()
}

fn is_exec(log: &LogFacts) -> bool {
    log.launcher.as_deref() == Some("codex_exec")
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Millis = 100_000;

    fn process(pid: u32, started_at: Millis, args: &[&str]) -> ProcessInfo {
        ProcessInfo {
            pid,
            started_at,
            name: "codex".into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: Some("/w".into()),
            ..ProcessInfo::default()
        }
    }

    fn log(id: &str, created_at: Millis, last_io: Millis) -> LogFacts {
        LogFacts {
            session_id: id.into(),
            launcher: Some("codex-tui".into()),
            cwd: Some("/w".into()),
            created_at: Some(created_at),
            last_io,
            ..LogFacts::default()
        }
    }

    fn update(
        cli: &mut CodexCli,
        processes: &[ProcessInfo],
        logs: &[LogFacts],
        now: Millis,
    ) -> Vec<(String, u32)> {
        let table = ProcessTable::new(processes.to_vec());
        let mut found: Vec<_> = cli.update(&table, logs.iter(), now).into_iter().collect();
        found.sort();
        found
    }

    #[test]
    fn a_conversation_belongs_to_the_process_that_created_it() {
        let one = [process(30, START, &["codex"])];
        let logs = [log("a", START + 2_000, START + 50_000)];
        let now = START + 60_000;
        assert_eq!(
            update(&mut CodexCli::default(), &one, &logs, now),
            [("a".into(), 30)]
        );
        // 監視を始める前に、別のプロセスが作ったのかもしれない。
        let late = [log("a", START + 20_000, START + 50_000)];
        assert!(update(&mut CodexCli::default(), &one, &late, now).is_empty());
        // 前から続いている会話を ID で再開した。
        let old = [log("a", 0, START + 50_000)];
        assert!(update(&mut CodexCli::default(), &one, &old, now).is_empty());
        let resumed = [process(30, START, &["codex", "resume", "a"])];
        assert_eq!(
            update(&mut CodexCli::default(), &resumed, &old, now),
            [("a".into(), 30)]
        );
    }

    #[test]
    fn a_new_conversation_takes_the_process_from_the_old_one() {
        let mut cli = CodexCli::default();
        let one = [process(30, START, &["codex"])];
        let first = log("a", START + 1_000, START + 5_000);
        let now = START + 10_000;
        assert_eq!(
            update(&mut cli, &one, std::slice::from_ref(&first), now),
            [("a".into(), 30)]
        );
        let logs = [first, log("b", START + 20_000, START + 21_000)];
        assert_eq!(
            update(&mut cli, &one, &logs, START + 22_000),
            [("b".into(), 30)]
        );
    }

    #[test]
    fn two_processes_in_one_place_are_told_apart_only_by_their_first_conversation() {
        let mut cli = CodexCli::default();
        let two = [
            process(30, START, &["codex"]),
            process(31, START + 30_000, &["codex"]),
        ];
        update(&mut cli, &two[..1], &[], START + 1_000);
        // 30 だけがあったときに作られた。31 はまだ何も書いていない。
        let first = log("a", START + 2_000, START + 40_000);
        let logs = [first.clone()];
        assert_eq!(
            update(&mut cli, &two, &logs, START + 41_000),
            [("a".into(), 30)]
        );
        // 2つとも動いているときに作られた会話は、どちらのものか分からない。
        let logs = [first, log("b", START + 32_000, START + 42_000)];
        assert!(update(&mut cli, &two, &logs, START + 43_000).is_empty());
    }

    #[test]
    fn a_finished_process_does_not_leave_its_conversation_to_another() {
        let mut cli = CodexCli::default();
        let two = [
            process(30, START, &["codex"]),
            process(31, START + 5_000, &["codex"]),
        ];
        update(&mut cli, &two[..1], &[], START + 1_000);
        let logs = [log("a", START + 6_000, START + 8_000)];
        assert!(update(&mut cli, &two, &logs, START + 9_000).is_empty());
        assert!(update(&mut cli, &two[..1], &logs, START + 11_000).is_empty());
    }

    #[test]
    fn the_process_that_has_the_log_open_owns_the_conversation() {
        let holding = |pid, open: &[&str]| ProcessInfo {
            conversations: open.iter().map(|&id| id.to_owned()).collect(),
            ..process(pid, START, &["codex"])
        };
        let now = START + 60_000;
        // 起動してしばらくしてから作られ、ほかに持ち主の分からない会話があっても、決められる。
        let logs = [
            log("a", START + 30_000, START + 50_000),
            log("b", START + 31_000, START + 55_000),
        ];
        let find =
            |processes: &[ProcessInfo]| update(&mut CodexCli::default(), processes, &logs, now);
        assert_eq!(find(&[holding(30, &["a"])]), [("a".into(), 30)]);
        let two = [holding(30, &["a"]), holding(31, &["b"])];
        assert_eq!(find(&two), [("a".into(), 30), ("b".into(), 31)]);
        // 前の会話のログをまだ閉じていないときは、後に書いたほうにする。
        assert_eq!(find(&[holding(30, &["a", "b"])]), [("b".into(), 30)]);
        // 同じ会話を2つの画面で開いていれば、どちらとも決めない。
        assert!(find(&[holding(30, &["a"]), holding(31, &["a"])]).is_empty());
        // 開いているログが一覧になければ、サブエージェントのものかもしれない。
        assert!(find(&[holding(30, &["c"])]).is_empty());
    }

    #[test]
    fn servers_and_exec_are_not_mixed_with_the_screen() {
        let mut exec = log("a", START + 1_000, START + 5_000);
        exec.launcher = Some("codex_exec".into());
        let logs = [exec];
        let now = START + 6_000;
        for args in [&["codex"][..], &["codex", "mcp-server"]] {
            let table = [process(30, START, args)];
            assert!(update(&mut CodexCli::default(), &table, &logs, now).is_empty());
        }
        let table = [process(30, START, &["codex", "exec", "直して"])];
        assert_eq!(
            update(&mut CodexCli::default(), &table, &logs, now),
            [("a".into(), 30)]
        );
    }
}
