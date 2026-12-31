//! 会話ログ1つから、一覧の1行を作る。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use shoherd_adapters::git::{name_of, worktree_of};
use shoherd_adapters::{
    AgyConversation, AgyReader, CmuxSurface, GrokReader, LogTail, OrcaData, ProcessInfo,
    ProcessTable, T3Data, T3Pending, is_orca,
};
use shoherd_core::{
    Activity, Delegation, Harness, Liveness, LogFacts, Millis, Origin, ProcessFacts, Session,
    Status, Summary, TerminateBlock, ToolCall, TurnEnd, display_line, first_line, judge, mask,
};

use crate::herdr::is_herdr;
use crate::open::app_of;
use crate::processes::{ProcessTracker, REUSED, Scan, is_from_claude_app, origin_of, viewer_of};
use crate::settings::Store;

/// 画面に渡す文の長さの上限（文字数）
const MAX_TEXT: usize = 300;

/// 最後に動いているのを見たときの端末。cmux、Herdr、Orca のどれでもなければ `None`
pub type Terminals = HashMap<String, Option<Origin>>;

pub struct Watched {
    pub tail: LogTail,
    pub subagent_at: Option<Millis>,
}

/// 1回の監視で、どのセッションにも共通の材料。
pub struct Round<'a> {
    pub store: &'a Store,
    pub scan: &'a Scan,
    pub t3: &'a T3Data,
    pub surfaces: &'a HashMap<String, CmuxSurface>,
    pub orca: &'a OrcaData,
    pub agy: &'a AgyReader,
    pub grok: &'a GrokReader,
    /// Codex の会話の名前
    pub names: &'a HashMap<String, String>,
    /// 終了の途中のセッション
    pub terminating: &'a HashSet<String>,
    pub awake_since: Millis,
    pub now: Millis,
}

/// 一覧の1行と、ほかの行と比べるための値。
pub struct Row {
    pub session: Session,
    /// 変更した作業ツリー。処理中でないか、監視対象外なら `None`
    pub edited: Option<HashSet<PathBuf>>,
    pub is_side_chat: bool,
}

impl Round<'_> {
    /// 一覧に出さない会話なら `None`
    pub fn row(
        &self,
        path: &Path,
        watched: &Watched,
        tracker: &mut ProcessTracker,
        terminals: &mut Terminals,
    ) -> Option<Row> {
        let harness = watched.tail.harness();
        let mut log = watched.tail.facts().clone();
        if log.is_subagent || log.session_id.is_empty() {
            return None;
        }
        let agy = self.agy.conversation(path);
        if agy.is_some_and(|conversation| conversation.is_subagent) {
            return None;
        }
        let grok = self.grok.conversation(path);
        if grok.is_some_and(|conversation| !conversation.is_listed()) {
            return None;
        }
        let activity = grok.and_then(|conversation| conversation.complete(&mut log, self.now));
        let thread = self.t3.thread_of(&log.session_id);
        if thread.is_none() && is_from_claude_app(&log) {
            return None;
        }
        // 親が待っている間も、サブエージェントが書いていれば進んでいる。
        let is_open = log.turn.as_ref().is_some_and(|turn| turn.ended.is_none())
            || !log.background_agents.is_empty();
        if let Some(at) = watched.subagent_at.filter(|_| is_open) {
            log.last_io = log.last_io.max(at);
        }

        let id = session_key(harness, &log);
        let origin = if thread.is_some() {
            Origin::T3Code
        } else {
            origin_of(&log)
        };
        let mut attached = tracker.attach(&id, harness, origin, &log, self.scan);
        // 前のプロセスと一緒に終わったエージェントは、終わったという記録が残らない。
        if let Some(started_at) = attached.started_at {
            log.background_agents.retain(|_, at| *at >= started_at);
        }
        if let Some(conversation) = agy {
            let has_exited = has_exited(&attached.facts);
            attached.facts.activity = conversation.complete(&mut log, has_exited, self.now);
        } else if let Some(conversation) = grok {
            attached.facts.activity = conversation.settle(&mut log, attached.started_at, activity);
        }
        if harness == Harness::OpenCode {
            reopen(&mut log, &attached.facts);
        }
        // Claude Code の記録は T3 Code より早く変わるので、答えた後の古い求めを拾わない。
        if harness != Harness::ClaudeCode
            && let Some(at) = thread.and_then(|(id, _)| self.t3.asking.get(id))
        {
            attached.facts.activity = Some(Activity::Asking { since: Some(*at) });
        }
        let screen = self.screen(harness, &log, attached.view.pid);
        let origin = self.terminal(&id, &log, origin, screen, terminals);
        let (status, summary, asked_at) = self.status(&id, &log, &attached.facts, agy)?;
        let mut process = attached.view;
        if self.terminating.contains(&id) {
            process.blocked = Some(TerminateBlock::InProgress);
        }

        let excluded = self.store.excluded().contains(&id);
        let edited = (!excluded && status.is_processing()).then(|| edited_trees(&log));
        let place = log.cwd.as_deref().and_then(worktree_of);
        let project = place
            .as_ref()
            .map(|worktree| worktree.repository.clone())
            .or_else(|| log.cwd.as_deref().and_then(name_of))
            .unwrap_or_default();
        let started_at = log.turn.as_ref().and_then(|turn| turn.started_at);
        // 裏のエージェントが許可を待っている間は、まだ終わっていない。
        let finished_at = finished_at(&log, status).filter(|_| asked_at.is_none());
        let is_unread = |at| status == Status::Completed && self.store.is_unread(&id, at);
        let session = Session {
            unread: finished_at.is_some_and(is_unread),
            harness,
            origin,
            title: thread
                .and_then(|(_, thread)| thread.title.as_ref())
                .and_then(|title| cleaned(title))
                .or_else(|| self.title(harness, &log)),
            status,
            summary: clean(summary),
            last_io: log.last_io,
            turn_started_at: started_at.filter(|_| status.is_processing()),
            finished_at,
            asked_at,
            last_duration: duration(&log, status, &attached.facts.liveness),
            context_tokens: log.context_tokens,
            usage: log.usage.clone(),
            worktree: place.map(|worktree| worktree.root),
            cwd: log.cwd.clone(),
            project,
            has_no_project: agy.is_some_and(|conversation| conversation.has_no_project),
            process,
            screen,
            conflicts: Vec::new(),
            delegation: thread.and_then(|(id, _)| delegation(self.t3, id, started_at)),
            excluded,
            color: self.store.color(&id),
            session_id: log.session_id,
            id,
        };
        Some(Row {
            session,
            edited,
            is_side_chat: thread.is_some_and(|(_, thread)| thread.is_side_chat),
        })
    }

    /// Orca のチャットでは、Orca に出ている名前にする。
    fn title(&self, harness: Harness, log: &LogFacts) -> Option<String> {
        let in_orca = self.orca.names.get(&log.session_id);
        let named = match harness {
            Harness::ClaudeCode | Harness::Agy | Harness::Grok | Harness::OpenCode => {
                log.title.as_ref()
            }
            Harness::Codex => self.names.get(&log.session_id),
        };
        in_orca
            .and_then(|title| cleaned(title))
            .or_else(|| named.map(|title| shorten(&mask(title))))
            .or_else(|| cleaned(log.first_prompt.as_deref()?))
    }

    /// 端末の中で動いているプロセス。`pid` は、会話を動かしているもの。
    fn screen(&self, harness: Harness, log: &LogFacts, pid: Option<u32>) -> Option<u32> {
        match harness {
            Harness::OpenCode => {
                let table = self.scan.table.as_ref()?;
                viewer_of(log.cwd.as_deref(), log.last_io, table).map(|process| process.pid)
            }
            // 共有サーバーの親は、最初に開いた画面のもの。この会話の画面とは限らない。
            Harness::Codex if origin_of(log) == Origin::CodexCli => {
                self.scan.codex_cli.get(&log.session_id).copied()
            }
            _ => pid,
        }
    }

    /// CLI を動かしている端末が分かれば、それを起動元にする。
    fn terminal(
        &self,
        id: &str,
        log: &LogFacts,
        origin: Origin,
        pid: Option<u32>,
        terminals: &mut Terminals,
    ) -> Origin {
        let surface = self.surfaces.get(&log.session_id);
        if let Some(found) = terminal_of(pid, surface, self.scan.table.as_ref()) {
            terminals.insert(id.to_owned(), found);
        }
        let is_cli = matches!(
            origin,
            Origin::ClaudeCli
                | Origin::CodexCli
                | Origin::AgyCli
                | Origin::GrokCli
                | Origin::OpenCodeCli
        );
        let is_in_orca = self.orca.sessions.contains(&log.session_id);
        let recorded = surface
            .map(|_| Origin::Cmux)
            .or(is_in_orca.then_some(Origin::Orca));
        match terminals.get(id).copied().unwrap_or(recorded) {
            Some(terminal) if is_cli => terminal,
            _ => origin,
        }
    }

    /// 状態と概要。一覧に出さない会話なら `None`
    fn status(
        &self,
        id: &str,
        log: &LogFacts,
        facts: &ProcessFacts,
        agy: Option<&AgyConversation>,
    ) -> Option<(Status, Summary, Option<Millis>)> {
        let thresholds = self.store.settings().thresholds();
        let judged = judge(log, facts, thresholds, self.awake_since, self.now)?;
        let is_terminated = self.store.terminated().iter().any(|mark| {
            mark.id == id && facts.liveness != Liveness::Alive && log.last_io <= mark.at + 5_000
        });
        if is_terminated && !self.terminating.contains(id) {
            return Some((Status::Stopped, Summary::StoppedByShoherd, None));
        }
        if judged.asked_at.is_some() {
            return Some((judged.status, judged.summary, judged.asked_at));
        }
        // 応答は終わっていても、裏の処理の結果を待って自分で再開する。
        let has_ended = matches!(judged.status, Status::Completed | Status::Waiting);
        let (status, summary) = match self.pending(log, facts, agy).filter(|_| has_ended) {
            Some(T3Pending {
                needs_user: true, ..
            }) => (Status::Waiting, judged.summary),
            Some(T3Pending { count, .. }) => (Status::Running, Summary::BackgroundTasks { count }),
            None => (judged.status, judged.summary),
        };
        Some((status, summary, None))
    }

    /// 結果を待っている、裏の処理。
    fn pending(
        &self,
        log: &LogFacts,
        facts: &ProcessFacts,
        agy: Option<&AgyConversation>,
    ) -> Option<T3Pending> {
        let is_alive = facts.liveness == Liveness::Alive;
        let pending = self.t3.pending.get(&log.session_id).filter(|_| is_alive);
        let is_held = agy.is_some_and(|conversation| conversation.background) && !has_exited(facts);
        pending.copied().or(is_held.then_some(T3Pending {
            count: 1,
            needs_user: false,
        }))
    }
}

/// サブエージェントが許可か答えを求めていれば、親の応答が終わっていても、求めている内容を出す。
fn reopen(log: &mut LogFacts, facts: &ProcessFacts) {
    let is_asking = matches!(facts.activity, Some(Activity::Asking { .. }));
    if let Some(turn) = log.turn.as_mut().filter(|_| is_asking) {
        turn.ended = None;
    }
}

fn has_exited(facts: &ProcessFacts) -> bool {
    matches!(facts.liveness, Liveness::Ended { .. })
}

/// 処理の中で変更したファイルがある作業ツリー。
fn edited_trees(log: &LogFacts) -> HashSet<PathBuf> {
    log.edited_files
        .iter()
        .filter_map(|file| Some(worktree_of(file.parent()?)?.root))
        .collect()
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
        if is_orca(one) {
            return Some(Origin::Orca);
        }
        is_cmux(one).then_some(Origin::Cmux)
    });
    Some(nearest.or(is_recorded.then_some(Origin::Cmux)))
}

/// 一覧の中で会話を見分ける ID。
pub fn session_key(harness: Harness, log: &LogFacts) -> String {
    format!("{}:{}", harness.key(), log.session_id)
}

/// 1行にまとめた文。空なら `None`
fn cleaned(text: &str) -> Option<String> {
    first_line(text).map(|line| shorten(&mask(line)))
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
        .map(|title| shorten(&mask(title)));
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

pub(crate) fn shorten(text: &str) -> String {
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
