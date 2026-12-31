//! Grok Build の CLI の会話。
//!
//! `~/.grok/sessions/<符号化したフォルダ>/<会話 ID>/` に保存する。サブエージェントの会話も、親と同じ
//! フォルダに並ぶ。
//!
//! - `events.jsonl` — 処理の始まりと終わり、承認待ち。会話を開いているプロセスが、開いたままにする
//! - `updates.jsonl` — 指示、発言、道具の引数、サブエージェント
//! - `summary.json` — 作業名、フォルダ、サブエージェントの会話か
//! - `subagents/<会話 ID>/` — その会話が始めたサブエージェント
//! - `prompt_context.json` — 作業フォルダと、使っているエージェントメモリの場所

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;
use shoherd_core::{
    Activity, Author, Harness, LimitKind, LogFacts, Millis, PendingTool, Remark, ToolCall, Turn,
    TurnEnd, first_line,
};

use crate::discover::{entries, modified_at};
use crate::disk::{Memory, Stored, files_in, open_log, parts_of};
use crate::lines::each_line;
use crate::log::{Parser, Tail, parse_time, start_turn};
use crate::process::open_files;
use crate::{HarnessHomes, ProcessInfo};

pub(crate) const EVENTS: &str = "events.jsonl";
/// エージェントメモリの中の、覚え書きを置くフォルダ。ほかは、覚え書きから作り直す索引など
const NOTES: [&str; 2] = ["topics", "observations"];
pub(crate) const UPDATES: &str = "updates.jsonl";
const ASK: &str = "ask_user_question";
const SPAWN: &str = "spawn_subagent";
/// 承認とは別に、利用者の答えを待つ道具
const ASKING: [&str; 2] = [ASK, "exit_plan_mode"];
/// 承認か答えを待っている。始まりの時刻は、道具と一緒に渡す
const ASKING_NOW: Activity = Activity::Asking { since: None };
/// 応答と裏のサブエージェントが終わってから、自分で次の処理を始めるまでの時間より、十分に長い時間
const LAG: Millis = 5_000;

/// 会話ログと、その更新時刻。
pub fn event_logs(homes: &HarnessHomes) -> impl Iterator<Item = (PathBuf, Millis)> + use<> {
    let folders = entries(&homes.grok.join("sessions"), true);
    let conversations = folders.flat_map(|(folder, _)| entries(&folder, true));
    conversations.filter_map(|(conversation, _)| {
        let path = conversation.join(EVENTS);
        let modified = modified_at(&path)?;
        Some((path, modified))
    })
}

/// 会話ログの場所から、会話 ID を取り出す。
pub fn conversation_id(events: &Path) -> Option<&str> {
    events.parent()?.file_name()?.to_str()
}

/// 作業ディレクトリのフォルダにある、すべての会話。1つの会話は、1つのフォルダに収まっている。
pub(crate) fn stored(folder: &Path) -> Vec<Stored> {
    // 会話のほかのフォルダが置かれても、巻き込まない。
    let is_one = |path: &PathBuf| {
        ["summary.json", "events.jsonl"]
            .map(|name| path.join(name))
            .iter()
            .any(|file| file.is_file())
    };
    let conversations = entries(folder, true).map(|(path, _)| path);
    let conversations: Vec<_> = conversations.filter(is_one).collect();
    let mut parents = HashMap::new();
    for parent in &conversations {
        for (child, _) in entries(&parent.join("subagents"), true) {
            parents.insert(name_of(&child), name_of(parent));
        }
    }
    let stored = conversations.into_iter().map(|path| {
        let summary = std::fs::read(path.join("summary.json")).unwrap_or_default();
        let summary = serde_json::from_slice::<Summary>(&summary).unwrap_or_default();
        let id = name_of(&path);
        Stored {
            title: summary.title(),
            cwd: summary.info.cwd,
            has_no_project: false,
            parent: parents.remove(&id),
            id,
            paths: vec![path],
            ..Stored::default()
        }
    });
    stored.collect()
}

/// エージェントメモリ。全体で共通のものと、リポジトリごとのものがある。
///
/// メモリを有効にして起動するだけで、中身のないフォルダができるので、覚え書きがあるものだけにする。
pub(crate) fn memories(home: &Path) -> Vec<Memory> {
    let root = home.join("memory-v2");
    let shared = [(root.join("global"), true)].into_iter();
    let projects = entries(&root.join("workspaces"), true).map(|(path, _)| (path, false));
    let found = shared.chain(projects).filter_map(|(location, is_shared)| {
        let notes: Vec<_> = NOTES
            .iter()
            .flat_map(|folder| {
                let notes = files_in(&location.join(folder)).into_iter();
                notes.map(move |(name, size)| (format!("{folder}/{name}"), size))
            })
            .collect();
        let has_notes = !notes.is_empty();
        let rest = parts_of(&location).into_iter();
        let rest = rest.filter(|(name, _)| !NOTES.contains(&name.trim_end_matches('/')));
        has_notes.then(|| Memory {
            harness: Harness::Grok,
            cwd: None,
            is_shared,
            root: root.clone(),
            parts: notes.into_iter().chain(rest).collect(),
            location,
        })
    });
    let mut found: Vec<_> = found.collect();
    if found.iter().any(|memory| !memory.is_shared) {
        let mut folders = memory_folders(home);
        for memory in &mut found {
            memory.cwd = folders.remove(&name_of(&memory.location));
        }
    }
    found
}

/// リポジトリごとのメモリのフォルダの名前と、そのディレクトリ。
///
/// メモリのフォルダには元の場所が書かれていないので、それを使った会話から調べる。同じリポジトリの
/// 作業ツリーやサブフォルダも1つを共有するので、いちばん短いものを選ぶ。
fn memory_folders(home: &Path) -> HashMap<String, PathBuf> {
    #[derive(Deserialize)]
    struct Context {
        memory_workspace_path: Option<PathBuf>,
        working_directory: Option<PathBuf>,
    }
    let folders = entries(&home.join("sessions"), true);
    let conversations = folders.flat_map(|(folder, _)| entries(&folder, true));
    let mut found: HashMap<String, PathBuf> = HashMap::new();
    for (conversation, _) in conversations {
        let context = std::fs::read(conversation.join("prompt_context.json")).unwrap_or_default();
        if let Ok(Context {
            memory_workspace_path: Some(memory),
            working_directory: Some(folder),
        }) = serde_json::from_slice(&context)
        {
            let known = found.entry(name_of(&memory)).or_insert(folder.clone());
            let order = |path: &Path| (path.as_os_str().len(), path.to_owned());
            if order(&folder) < order(known) {
                *known = folder;
            }
        }
    }
    found
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// 会話を開くことがあるプロセスか。配布されている実行ファイルの名前には、OS の名前が付く。
pub fn is_grok(process: &ProcessInfo) -> bool {
    process.name == "grok" || process.name.starts_with("grok-")
}

/// プロセスが開いている会話。その会話が始めたサブエージェントは除く。
pub(crate) fn conversations_of(pid: u32) -> Vec<String> {
    let files = open_files(pid);
    let is_events = |path: &&PathBuf| path.file_name().is_some_and(|name| name == EVENTS);
    let folders: HashSet<_> = files
        .iter()
        .filter(is_events)
        .filter_map(|path| path.parent())
        .collect();
    let is_child = |id: &str| {
        let mut parents = folders.iter().map(|folder| folder.join("subagents"));
        parents.any(|children| children.join(id).is_dir())
    };
    let ids = folders
        .iter()
        .filter_map(|folder| folder.file_name()?.to_str());
    ids.filter(|id| !is_child(id)).map(str::to_owned).collect()
}

/// `events.jsonl` を読む。`pending` には、利用者を待っている道具だけを入れる。
#[derive(Debug, Default)]
pub struct GrokParser(LogFacts);

#[derive(Deserialize)]
struct Event {
    ts: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    tool_name: String,
    #[serde(default)]
    outcome: String,
}

impl Parser for GrokParser {
    fn facts(&self) -> &LogFacts {
        &self.0
    }

    fn facts_mut(&mut self) -> &mut LogFacts {
        &mut self.0
    }

    fn has_start(&self) -> bool {
        has_start(&self.0)
    }

    fn push(&mut self, line: &[u8]) {
        let Ok(event) = serde_json::from_slice::<Event>(line) else {
            return;
        };
        let Some(at) = parse_time(&event.ts) else {
            return;
        };
        let facts = &mut self.0;
        facts.last_io = at;
        let tool = event.tool_name;
        let is_asking = ASKING.contains(&tool.as_str());
        match event.kind.as_str() {
            "turn_started" => start_turn(facts, Some(at)),
            "turn_ended" => {
                let end = match event.outcome.as_str() {
                    "cancelled" => TurnEnd::Interrupted,
                    "error" => TurnEnd::Failed,
                    _ => TurnEnd::Normal,
                };
                let unknown = Turn {
                    started_at: None,
                    ended: None,
                };
                facts.turn.get_or_insert(unknown).ended = Some((at, end));
                facts.pending.clear();
            }
            // 引数を間違えた道具は、終わったことが書かれない。次に進めば、もう待っていない。
            "loop_started" => facts.pending.clear(),
            "permission_requested" => facts.pending.push(waiting(tool, at)),
            "tool_started" if is_asking => facts.pending.push(waiting(tool, at)),
            "permission_resolved" => answered(facts, &tool),
            // 同じ道具を並べて使うと、承認を待つ間に、ほかの1つが終わることがある。
            "tool_completed" if is_asking => answered(facts, &tool),
            _ => {}
        }
    }

    fn finish(&mut self, path: &Path, _: Millis) {
        self.0.session_id = conversation_id(path).unwrap_or_default().to_owned();
        self.0.launcher = Some("grok".to_owned());
    }
}

fn has_start(facts: &LogFacts) -> bool {
    let turn = facts.turn.as_ref();
    turn.is_some_and(|turn| turn.started_at.is_some())
}

fn waiting(tool: String, at: Millis) -> PendingTool {
    PendingTool {
        id: String::new(),
        question: (tool == ASK).then(String::new),
        call: ToolCall {
            name: tool,
            detail: None,
        },
        started_at: at,
        timeout: None,
        needs_approval: false,
    }
}

fn answered(facts: &mut LogFacts, tool: &str) {
    let found = facts.pending.iter().position(|one| one.call.name == tool);
    if let Some(index) = found {
        facts.pending.remove(index);
    }
}

/// `updates.jsonl` を読む。処理が終わったかは、ここからは分からない。
#[derive(Debug, Default)]
struct Story {
    facts: LogFacts,
    /// 最後の行が発言か。続きの発言は、別の行に分かれて書かれる
    is_speaking: bool,
    /// 終わった裏のサブエージェントのうち、その結果を受けた処理がまだ始まっていないものと、終わった時刻
    finished: BTreeMap<String, Millis>,
    /// 制限のためにあきらめた時刻
    limited_at: Option<Millis>,
}

#[derive(Deserialize)]
struct Line<'a> {
    /// 秒
    timestamp: Millis,
    #[serde(borrow)]
    params: Params<'a>,
}

#[derive(Deserialize)]
struct Params<'a> {
    #[serde(borrow)]
    update: Update<'a>,
    #[serde(default, rename = "_meta")]
    meta: Meta,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Meta {
    agent_timestamp_ms: Option<Millis>,
    total_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Update<'a> {
    #[serde(rename = "sessionUpdate")]
    kind: String,
    /// 発言では `Text`、道具の結果では `Part` の配列
    #[serde(borrow)]
    content: Option<&'a RawValue>,
    #[serde(default, rename = "toolCallId", alias = "tool_call_id")]
    call_id: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "rawInput")]
    input: Value,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    child_session_id: String,
    #[serde(default)]
    is_rate_limited: bool,
    /// 圧縮した後の、コンテキストの量
    tokens_after: Option<u64>,
}

#[derive(Deserialize)]
struct Text {
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: String,
    path: Option<PathBuf>,
}

impl Update<'_> {
    fn text(&self) -> String {
        let content = self.content.map(RawValue::get).unwrap_or_default();
        serde_json::from_str::<Text>(content).map_or_else(|_| String::new(), |one| one.text)
    }

    /// 変更したファイル。
    fn changed(&self) -> Vec<PathBuf> {
        let content = self.content.map(RawValue::get).unwrap_or_default();
        let parts: Vec<Part> = serde_json::from_str(content).unwrap_or_default();
        let diffs = parts.into_iter().filter(|part| part.kind == "diff");
        diffs.filter_map(|part| part.path).collect()
    }

    fn call(self, at: Millis) -> PendingTool {
        let input = &self.input;
        let detail = tool_detail(input);
        let question = input["questions"][0]["question"].as_str();
        PendingTool {
            id: self.call_id,
            question: (self.title == ASK).then(|| question.unwrap_or_default().to_owned()),
            timeout: input["timeout"].as_i64().filter(|timeout| *timeout > 0),
            needs_approval: false,
            call: ToolCall {
                name: self.title,
                detail,
            },
            started_at: at,
        }
    }
}

/// 道具の引数のうち、何をするかが分かるもの。
pub(crate) fn tool_detail(input: &Value) -> Option<String> {
    const DETAILS: [&str; 11] = [
        "command",
        "file_path",
        "filePath",
        "target_file",
        "target_directory",
        "pattern",
        "query",
        "url",
        "tool_name",
        "path",
        "description",
    ];
    let detail = DETAILS.iter().find_map(|name| input[name].as_str());
    detail.and_then(first_line).map(str::to_owned)
}

/// 会話のフォルダの記録から、今のコンテキストの量を読む。
pub(crate) fn context_tokens(conversation: &Path) -> io::Result<Option<u64>> {
    let mut story = Story::default();
    each_line(open_log(&conversation.join(UPDATES))?, |line| {
        story.push(line)
    })?;
    Ok(story.facts.context_tokens)
}

/// 会話のすべての発言。`chat_history.jsonl` は圧縮すると書き直されるが、こちらには残る。
///
/// 1つの返事は、続けて書かれた何行かに分かれる。
pub(crate) fn remarks(events: &Path) -> io::Result<Vec<Remark>> {
    let mut found: Vec<(Author, Millis, String)> = Vec::new();
    let mut was_speaking = false;
    each_line(open_log(&events.with_file_name(UPDATES))?, |line| {
        let Ok(Line { timestamp, params }) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        let at = params.meta.agent_timestamp_ms.unwrap_or(timestamp * 1000);
        let update = params.update;
        let is_speaking = update.kind == "agent_message_chunk";
        let text = update.text();
        match found.last_mut().filter(|_| is_speaking && was_speaking) {
            Some((_, _, last)) => last.push_str(&text),
            None if is_speaking => found.push((Author::Agent, at, text)),
            // サブエージェントの結果も、利用者の指示と同じ形で渡される。
            None if update.kind == "user_message_chunk"
                && !text.starts_with("<system-reminder>") =>
            {
                found.push((Author::User, at, text));
            }
            None => {}
        }
        was_speaking = is_speaking;
    })?;
    let remarks = found.into_iter();
    let remarks = remarks.map(|(author, at, text)| Remark::new(author, Some(at), &text));
    Ok(remarks.collect())
}

impl Parser for Story {
    fn facts(&self) -> &LogFacts {
        &self.facts
    }

    fn facts_mut(&mut self) -> &mut LogFacts {
        &mut self.facts
    }

    fn has_start(&self) -> bool {
        has_start(&self.facts)
    }

    fn push(&mut self, line: &[u8]) {
        let Ok(Line { timestamp, params }) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        let Params { update, meta } = params;
        // 会話を開いただけでも書かれる。
        if matches!(
            update.kind.as_str(),
            "available_commands_update" | "current_mode_update"
        ) {
            return;
        }
        let at = meta.agent_timestamp_ms.unwrap_or(timestamp * 1000);
        let was_speaking = std::mem::take(&mut self.is_speaking);
        let facts = &mut self.facts;
        facts.last_io = facts.last_io.max(at);
        if let Some(tokens) = meta.total_tokens.filter(|tokens| *tokens > 0) {
            facts.context_tokens = Some(tokens);
        }
        match update.kind.as_str() {
            "user_message_chunk" => {
                // 書かれるのが遅れるので、処理の途中で終わったものは残す。
                self.finished.retain(|_, finished_at| *finished_at > at);
                start_turn(facts, Some(at));
                let text = update.text();
                // サブエージェントの結果も、利用者の指示と同じ形で渡される。
                if facts.first_prompt.is_none() && !text.starts_with("<system-reminder>") {
                    facts.first_prompt = first_line(&text).map(str::to_owned);
                }
            }
            "agent_message_chunk" => {
                self.is_speaking = true;
                let text = facts.last_text.get_or_insert_default();
                if !was_speaking {
                    text.clear();
                }
                text.push_str(&update.text());
            }
            "tool_call" => {
                let tool = update.call(at);
                facts.last_tool = Some(tool.call.clone());
                facts.pending.push(tool);
            }
            "tool_call_update" => {
                facts.edited_files.extend(update.changed());
                if matches!(update.status.as_deref(), Some("completed" | "failed")) {
                    facts.pending.retain(|tool| tool.id != update.call_id);
                }
            }
            "subagent_spawned" => {
                facts.background_agents.insert(update.child_session_id, at);
            }
            "subagent_finished" => {
                facts.background_agents.remove(&update.child_session_id);
                // 終わるのを待っていた親は、同じ処理の中で結果を受け取る。
                if !facts.pending.iter().any(|tool| tool.call.name == SPAWN) {
                    self.finished.insert(update.child_session_id, at);
                }
            }
            // 初めから裏で始めたときと、長引いて途中から裏に回したときがある。
            "task_backgrounded" => {
                let is_own = |tool: &&PendingTool| tool.id == update.call_id;
                let called = facts.pending.iter().find(is_own);
                let called_at = called.map(|tool| tool.started_at);
                facts.background_commands.extend(called_at);
                facts.background_commands.push(at);
            }
            "retry_state" => self.limited_at = update.is_rate_limited.then_some(at),
            "auto_compact_started" => facts.compacting = true,
            "auto_compact_completed" | "auto_compact_failed" | "auto_compact_cancelled" => {
                facts.compacting = false;
                facts.context_tokens = update.tokens_after.or(facts.context_tokens);
            }
            _ => {}
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct Summary {
    #[serde(default)]
    info: Info,
    generated_title: Option<String>,
    session_summary: Option<String>,
    session_kind: Option<String>,
}

impl Summary {
    fn title(&self) -> Option<String> {
        let titles = [&self.generated_title, &self.session_summary];
        let mut titles = titles.into_iter().flatten();
        titles.find(|title| !title.trim().is_empty()).cloned()
    }
}

#[derive(Debug, Default, Deserialize)]
struct Info {
    cwd: Option<PathBuf>,
}

/// `events.jsonl` にはない、会話の情報。
pub struct GrokConversation {
    summary: Summary,
    summary_at: Option<Millis>,
    story: Tail<Story>,
    /// 動いているサブエージェントが、最後に書いた時刻
    children_at: Option<Millis>,
    /// サブエージェントの会話 ID と、そこで承認を待っている道具
    asked: Option<(String, PendingTool)>,
}

impl GrokConversation {
    fn new(folder: &Path) -> Self {
        Self {
            summary: Summary::default(),
            summary_at: None,
            story: Tail::new(Story::default, folder.join(UPDATES)),
            children_at: None,
            asked: None,
        }
    }

    /// `is_asking` は、利用者を待っている道具があるか。
    fn refresh(&mut self, folder: &Path, is_asking: bool) {
        let path = folder.join("summary.json");
        let modified = modified_at(&path);
        if modified.is_some() && modified != self.summary_at {
            let text = std::fs::read(&path).unwrap_or_default();
            // 書き換えている途中なら、次に読む。
            if let Ok(summary) = serde_json::from_slice(&text) {
                (self.summary, self.summary_at) = (summary, modified);
            }
        }
        // サブエージェントの記録は、承認を待つ道具の引数が要るときだけ読む。
        if !self.is_listed() && !is_asking {
            return;
        }
        // 最初の指示が書かれるまで、ファイルはない。
        let _ = self.story.update();
        let children = self.story.parser.facts.background_agents.keys();
        let logs = children.flat_map(|id| {
            let child = folder.with_file_name(id);
            [EVENTS, UPDATES].map(|name| child.join(name))
        });
        self.children_at = logs.filter_map(|path| modified_at(&path)).max();
    }

    /// 利用者が始めた会話か。サブエージェントの会話かが分かるまでは `false`
    pub fn is_listed(&self) -> bool {
        self.summary_at.is_some() && self.summary.session_kind.as_deref() != Some("subagent")
    }

    /// 会話ログから分かったことを補い、処理中か（終わっていれば `None`）を返す。
    ///
    /// 終わったかは `events.jsonl` で決める。ただし、裏のサブエージェントが終わると自分で再開するので、
    /// その直後と、次の指示だけが先に読めた間は、処理中として扱う（specs/GrokTurn.tla）。
    pub fn complete(&self, log: &mut LogFacts, now: Millis) -> Option<Activity> {
        let summary = &self.summary;
        log.title = summary.title();
        log.cwd.clone_from(&summary.info.cwd);

        let Story {
            facts: story,
            finished,
            limited_at,
            ..
        } = &self.story.parser;
        let is_recent = |at: Millis| now - at < LAG;
        log.first_prompt.clone_from(&story.first_prompt);
        log.context_tokens = story.context_tokens;
        log.last_io = log.last_io.max(story.last_io);
        log.last_io = log.last_io.max(self.children_at.unwrap_or_default());
        log.background_agents.clone_from(&story.background_agents);
        log.background_commands
            .clone_from(&story.background_commands);

        let turn = log.turn.as_mut()?;
        let told = story.turn.as_ref().and_then(|turn| turn.started_at);
        if let (Some(told), Some((ended, _))) = (told, &turn.ended)
            && told > *ended
            && is_recent(told)
        {
            *turn = Turn {
                started_at: Some(told),
                ended: None,
            };
        }
        // 指示の文は遅れて書かれる。それまでは、前の処理のことしか分からない。
        let is_same = story.turn.is_some()
            && told.is_none_or(|told| turn.started_at.is_none_or(|at| told >= at));
        let asked = log.pending.pop();
        log.pending.clear();
        if is_same {
            log.last_text.clone_from(&story.last_text);
            log.last_tool.clone_from(&story.last_tool);
            log.edited_files.clone_from(&story.edited_files);
        }
        if let Some((ended, end)) = &mut turn.ended {
            let ended = *ended;
            let waking = finished.iter().filter(|(_, at)| is_recent(ended.max(**at)));
            let waking = waking.map(|(id, at)| (id.clone(), *at));
            log.background_agents.extend(waking);
            // 秒までしか書かれないので、処理が始まった秒から数える。
            let started = turn.started_at.map(|at| at - at % 1000);
            if *end == TurnEnd::Failed && limited_at.is_some() && *limited_at >= started {
                *end = TurnEnd::Limited {
                    kind: LimitKind::Rate,
                    resets_at: None,
                };
            }
            return None;
        }
        if is_same {
            log.compacting = story.compacting;
            log.pending.clone_from(&story.pending);
        }
        let Some(asked) = asked else {
            // 答えた後も、結果が書かれるまでは質問が残る。
            log.pending.iter_mut().for_each(|tool| tool.question = None);
            return Some(Activity::Busy);
        };
        // 並べて使った道具のうち、待っているものを最後にする。
        let is_asked = |tool: &PendingTool| tool.call.name == asked.call.name;
        let found = log.pending.iter().rposition(is_asked);
        let tool = found.map(|index| log.pending.remove(index));
        log.pending.push(tool.unwrap_or(asked));
        Some(ASKING_NOW)
    }

    /// 会話を開いているプロセスの起動時刻から分かることを補い、処理中かを返す。
    ///
    /// `log.background_agents` には、そのプロセスで動いているものだけを残しておく。
    pub fn settle(
        &self,
        log: &mut LogFacts,
        process_started_at: Option<Millis>,
        activity: Option<Activity>,
    ) -> Option<Activity> {
        let (Some(turn), Some(process_started_at)) = (&mut log.turn, process_started_at) else {
            return activity;
        };
        // 前のプロセスが途中で終わると、終わったことが書かれない。続きから開いただけでは、何も動かない。
        let is_from_before = turn.started_at.is_some_and(|at| at < process_started_at);
        if turn.ended.is_none() && is_from_before {
            log.pending.clear();
            return Some(Activity::Idle);
        }
        // サブエージェントの承認も、親の画面で求められる。
        let asked = self.asked.as_ref();
        let asked = asked.filter(|(id, _)| log.background_agents.contains_key(id));
        let Some((_, tool)) = asked.filter(|_| activity != Some(ASKING_NOW)) else {
            return activity;
        };
        turn.ended = None;
        log.pending.push(tool.clone());
        Some(ASKING_NOW)
    }
}

#[derive(Default)]
pub struct GrokReader(HashMap<PathBuf, GrokConversation>);

impl GrokReader {
    /// `logs` は、監視している会話の `events.jsonl` と、そこから分かったこと。
    pub fn refresh<'a>(
        &mut self,
        logs: impl Iterator<Item = (&'a Path, &'a LogFacts)>,
        now: Millis,
    ) {
        let mut old = std::mem::take(&mut self.0);
        let mut asked = HashMap::new();
        for (path, facts) in logs {
            let Some(folder) = path.parent() else {
                continue;
            };
            let known = old.remove(path);
            let mut one = known.unwrap_or_else(|| GrokConversation::new(folder));
            let is_asking = !facts.pending.is_empty();
            one.refresh(folder, is_asking);
            if is_asking && !one.is_listed() {
                let mut log = facts.clone();
                one.complete(&mut log, now);
                asked.extend(log.pending.pop().map(|tool| (folder.to_owned(), tool)));
            }
            self.0.insert(path.to_owned(), one);
        }
        for (path, one) in &mut self.0 {
            let children = one.story.parser.facts.background_agents.keys();
            one.asked = path.parent().and_then(|folder| {
                let tool = |id: &String| asked.get(&folder.with_file_name(id)).cloned();
                children
                    .clone()
                    .find_map(|id| Some((id.clone(), tool(id)?)))
            });
        }
    }

    /// 会話ログの場所から、その会話の情報を引く。
    pub fn conversation(&self, events: &Path) -> Option<&GrokConversation> {
        self.0.get(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn at(second: i64) -> Millis {
        parse_time("2026-12-24T01:00:00Z").unwrap() + second * 1000
    }

    fn event(second: i64, kind: &str, rest: &Value) -> String {
        let mut line = json!({"ts": format!("2026-12-24T01:00:{second:02}Z"), "type": kind});
        let line_map = line.as_object_mut().unwrap();
        line_map.extend(rest.as_object().unwrap().clone());
        line.to_string()
    }

    fn tool(second: i64, kind: &str, name: &str) -> String {
        event(second, kind, &json!({"tool_name": name}))
    }

    fn started(second: i64) -> String {
        event(second, "turn_started", &json!({}))
    }

    fn ended(second: i64, outcome: &str) -> String {
        event(second, "turn_ended", &json!({"outcome": outcome}))
    }

    fn update(second: i64, kind: &str, rest: &Value) -> String {
        let mut update = json!({"sessionUpdate": kind});
        let fields = update.as_object_mut().unwrap();
        fields.extend(rest.as_object().unwrap().clone());
        let meta = json!({"agentTimestampMs": at(second), "totalTokens": 1000 + second});
        json!({"timestamp": at(second) / 1000, "method": "session/update",
               "params": {"sessionId": "g1", "update": update, "_meta": meta}})
        .to_string()
    }

    /// Grok が足した種類の行。ミリ秒の時刻がない。
    fn extra(second: i64, kind: &str, rest: &Value) -> String {
        let mut line: Value = serde_json::from_str(&update(second, kind, rest)).unwrap();
        line["params"].as_object_mut().unwrap().remove("_meta");
        line.to_string()
    }

    fn says(second: i64, kind: &str, text: &str) -> String {
        update(
            second,
            kind,
            &json!({"content": {"type": "text", "text": text}}),
        )
    }

    fn calls(second: i64, id: &str, name: &str, input: &Value) -> String {
        let call = json!({"toolCallId": id, "title": name, "rawInput": input});
        update(second, "tool_call", &call)
    }

    fn read<P: Parser>(mut parser: P, lines: &[String]) -> P {
        for line in lines {
            parser.push(line.as_bytes());
        }
        parser
    }

    /// 2つの記録を読み、`now` 秒の時点の結果を返す。
    fn completed(events: &[String], updates: &[String], now: i64) -> (LogFacts, Option<Activity>) {
        let mut log = read(GrokParser::default(), events).0;
        let mut conversation = GrokConversation::new(Path::new("/g/sessions/w/g1"));
        conversation.story.parser = read(Story::default(), updates);
        let activity = conversation.complete(&mut log, at(now));
        (log, activity)
    }

    fn end_of(log: &LogFacts) -> Option<TurnEnd> {
        let turn = log.turn.as_ref().unwrap();
        turn.ended.as_ref().map(|(_, end)| end.clone())
    }

    #[test]
    fn a_tool_that_needs_approval_is_shown_with_its_arguments() {
        let command = json!({"command": "pnpm test\n", "timeout": 5000});
        let edit = json!({"content": [{"type": "diff", "path": "/w/a.rs"}], "kind": "edit",
                          "toolCallId": "a", "status": "completed"});
        let mut updates = vec![
            says(0, "user_message_chunk", "一覧を直して\n詳しく"),
            says(1, "agent_message_chunk", "調べ"),
            says(1, "agent_message_chunk", "ます。"),
            calls(1, "a", "search_replace", &json!({"file_path": "/w/a.rs"})),
            update(2, "tool_call_update", &edit),
            calls(3, "b", "run_terminal_command", &command),
            calls(3, "c", "grep", &json!({"pattern": "x"})),
        ];
        let mut events = vec![
            started(0),
            tool(1, "tool_started", "search_replace"),
            tool(3, "tool_started", "run_terminal_command"),
            tool(3, "permission_requested", "run_terminal_command"),
        ];
        let (log, activity) = completed(&events, &updates, 4);
        assert_eq!(activity, Some(ASKING_NOW));
        let names: Vec<_> = log.pending.iter().map(|tool| &tool.call.name).collect();
        assert_eq!(names, ["grep", "run_terminal_command"]);
        assert_eq!(log.pending[1].call.detail.as_deref(), Some("pnpm test"));
        assert_eq!(log.pending[1].timeout, Some(5000));
        assert_eq!(log.first_prompt.as_deref(), Some("一覧を直して"));
        assert_eq!(log.last_text.as_deref(), Some("調べます。"));
        assert!(log.edited_files.contains(Path::new("/w/a.rs")));
        assert_eq!(log.context_tokens, Some(1003));

        // 並べて使った、同じ名前の別の道具が終わっても、承認はまだ待っている。
        events.push(tool(5, "tool_completed", "run_terminal_command"));
        assert_eq!(completed(&events, &updates, 5).1, Some(ASKING_NOW));
        events.push(tool(6, "permission_resolved", "run_terminal_command"));
        assert_eq!(completed(&events, &updates, 6).1, Some(Activity::Busy));

        events.push(ended(7, "completed"));
        updates.push(says(7, "agent_message_chunk", "直しました。"));
        let (log, activity) = completed(&events, &updates, 7);
        assert_eq!((end_of(&log), activity), (Some(TurnEnd::Normal), None));
        assert_eq!(log.last_text.as_deref(), Some("直しました。"));
        assert!(log.pending.is_empty());
    }

    #[test]
    fn questions_wait_for_the_user_until_they_are_answered() {
        let question = json!({"questions": [{"question": "どちらにしますか？"}]});
        let updates = [
            says(0, "user_message_chunk", "直して"),
            calls(1, "a", ASK, &question),
        ];
        let mut events = vec![
            started(0),
            tool(1, "tool_started", ASK),
            tool(1, "permission_requested", ASK),
            tool(1, "permission_resolved", ASK),
        ];
        let question = |log: &LogFacts| log.pending[0].question.clone();
        let (log, activity) = completed(&events, &updates, 2);
        assert_eq!(question(&log).as_deref(), Some("どちらにしますか？"));
        assert_eq!(activity, Some(ASKING_NOW));
        // 引数がまだ書かれていなくても、待っていることは分かる。
        let (log, activity) = completed(&events, &[], 2);
        assert_eq!(
            (question(&log), activity),
            (Some(String::new()), Some(ASKING_NOW))
        );

        events.push(tool(3, "tool_completed", ASK));
        let (log, activity) = completed(&events, &updates, 3);
        assert_eq!((question(&log), activity), (None, Some(Activity::Busy)));

        // 引数を間違えた道具は、終わったことが書かれない。
        events.push(tool(4, "tool_started", ASK));
        assert_eq!(completed(&events, &updates, 4).1, Some(ASKING_NOW));
        events.push(event(5, "loop_started", &json!({})));
        assert_eq!(completed(&events, &updates, 5).1, Some(Activity::Busy));
    }

    #[test]
    fn a_turn_ends_as_recorded_and_a_limit_is_told_apart_from_a_failure() {
        let limited = json!({"type": "exhausted", "is_rate_limited": true});
        let limit = TurnEnd::Limited {
            kind: LimitKind::Rate,
            resets_at: None,
        };
        let updates = [
            extra(1, "retry_state", &limited),
            says(1, "user_message_chunk", "直して"),
        ];
        let end = |outcome, updates: &[String]| {
            end_of(&completed(&[started(1), ended(2, outcome)], updates, 2).0)
        };
        assert_eq!(end("error", &updates), Some(limit));
        assert_eq!(end("error", &updates[1..]), Some(TurnEnd::Failed));
        assert_eq!(end("cancelled", &updates), Some(TurnEnd::Interrupted));

        // 次の処理が別の理由で失敗したら、前の制限のせいにしない。
        let events = [started(1), ended(2, "error"), started(3), ended(4, "error")];
        let log = completed(&events, &updates, 4).0;
        assert_eq!(end_of(&log), Some(TurnEnd::Failed));
    }

    /// 裏のサブエージェントが終わると、Grok は自分で次の処理を始める（specs/GrokTurn.tla）。
    #[test]
    fn a_turn_with_a_background_agent_is_not_over_until_its_result_is_used() {
        let child = json!({"child_session_id": "c1"});
        let mut events = vec![started(0), ended(2, "completed")];
        let mut updates = vec![
            says(0, "user_message_chunk", "調べて"),
            extra(1, "subagent_spawned", &child),
            says(2, "agent_message_chunk", "結果を待ちます。"),
        ];
        let waiting = |events: &[String], updates: &[String], now| {
            completed(events, updates, now).0.background_agents.len()
        };
        assert_eq!(waiting(&events, &updates, 30), 1);

        updates.push(extra(30, "subagent_finished", &child));
        assert_eq!(waiting(&events, &updates, 31), 1);
        // 自分で再開しない設定なら、少し待って完了にする。
        assert_eq!(waiting(&events, &updates, 36), 0);

        // 指示の文だけが先に読めた。
        let result = "<system-reminder>\nBackground subagent completed";
        updates.push(says(32, "user_message_chunk", result));
        let (log, activity) = completed(&events, &updates, 32);
        assert_eq!((end_of(&log), activity), (None, Some(Activity::Busy)));
        assert_eq!(log.first_prompt.as_deref(), Some("調べて"));

        events.push(started(32));
        let (log, activity) = completed(&events, &updates, 33);
        assert_eq!((end_of(&log), activity), (None, Some(Activity::Busy)));
        assert!(log.background_agents.is_empty());
    }

    #[test]
    fn a_result_that_arrives_mid_turn_is_used_in_the_next_one_unless_it_was_awaited() {
        let child = json!({"child_session_id": "c1"});
        let events = [started(0), ended(40, "completed")];
        let left = |spawned: &[String], now| {
            let mut updates = vec![says(0, "user_message_chunk", "調べて")];
            updates.extend_from_slice(spawned);
            updates.push(extra(1, "subagent_spawned", &child));
            updates.push(extra(20, "subagent_finished", &child));
            updates.push(says(40, "agent_message_chunk", "調べました。"));
            completed(&events, &updates, now).0.background_agents.len()
        };
        assert_eq!((left(&[], 41), left(&[], 46)), (1, 0));
        // 結果を待っていた親は、同じ処理の中で受け取る。
        assert_eq!(left(&[calls(1, "a", SPAWN, &json!({}))], 41), 0);
    }

    /// 自分で裏に回したコマンドは、止めた後に残っていても警告しない。
    #[test]
    fn commands_sent_to_the_background_are_remembered() {
        let sent = json!({"tool_call_id": "a", "command": "pnpm dev"});
        let updates = [
            says(0, "user_message_chunk", "動かして"),
            calls(1, "a", "run_terminal_command", &json!({})),
            extra(11, "task_backgrounded", &sent),
        ];
        let story = read(Story::default(), &updates);
        assert_eq!(story.facts.background_commands, [at(1), at(11)]);
        let log = completed(&[started(0)], &updates, 12).0;
        assert_eq!(log.background_commands, [at(1), at(11)]);
    }

    /// 指示の文がはるか前にあると、末尾だけを読んでも始まりが分からない。
    #[test]
    fn details_of_a_very_long_turn_are_used() {
        let mut conversation = GrokConversation::new(Path::new("/g/sessions/w/g1"));
        let updates = [calls(1, "a", "grep", &json!({"pattern": "x"}))];
        conversation.story.parser = read(Story::default(), &updates);
        assert!(!conversation.story.parser.has_start());
        conversation.story.parser.facts.turn = Some(Turn {
            started_at: None,
            ended: None,
        });
        let mut log = read(GrokParser::default(), &[started(0)]).0;
        conversation.complete(&mut log, at(2));
        assert_eq!(log.pending.len(), 1);
    }

    #[test]
    fn details_of_the_previous_turn_are_not_used() {
        let updates = [
            says(0, "user_message_chunk", "直して"),
            calls(1, "a", "read_file", &json!({"target_file": "/w/a"})),
        ];
        let events = [started(0), ended(2, "cancelled"), started(5)];
        let (log, activity) = completed(&events, &updates, 5);
        assert_eq!((&log.last_tool, log.pending.len()), (&None, 0));
        assert_eq!(activity, Some(Activity::Busy));
    }

    #[test]
    fn conversations_are_read_from_their_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let homes = crate::disk::tests::homes(&root);
        let place = homes.grok.join("sessions/%2Fw");
        let write = |path: &str, text: &str| {
            let path = place.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("prompt_history.jsonl", "{}\n");
        write("g1/events.jsonl", &format!("{}\n", started(0)));
        write("g1/subagents/c1/meta.json", "{}");
        write("c1/events.jsonl", &format!("{}\n", started(1)));
        write(
            "g1/updates.jsonl",
            &format!(
                "{}\n{}\n",
                says(0, "user_message_chunk", "調べて"),
                extra(1, "subagent_spawned", &json!({"child_session_id": "c1"}))
            ),
        );
        let mut logs: Vec<_> = event_logs(&homes).map(|(path, _)| path).collect();
        logs.sort();
        let [child, parent] = &logs[..] else {
            panic!("{logs:?}");
        };
        assert_eq!(conversation_id(parent), Some("g1"));

        let mut reader = GrokReader::default();
        let facts = LogFacts::default();
        let mut refresh = || {
            reader.refresh(logs.iter().map(|path| (path.as_path(), &facts)), at(0));
            [parent, child].map(|path| {
                let one = reader.conversation(path).unwrap();
                let mut log = LogFacts::default();
                one.complete(&mut log, at(0));
                (one.is_listed(), log)
            })
        };
        // 誰が始めた会話かが分かるまでは出さない。
        assert_eq!(refresh().map(|(is_listed, _)| is_listed), [false, false]);
        write("g1/summary.json", "{");
        assert!(!refresh()[0].0);

        let summary = |title: &str, kind: Option<&str>| {
            json!({"info": {"cwd": "/w"}, "generated_title": title, "session_summary": "調べて",
                   "session_kind": kind})
            .to_string()
        };
        write("g1/summary.json", &summary("", None));
        write("c1/summary.json", &summary("", Some("subagent")));
        let [(is_listed, log), (is_child_listed, _)] = refresh();
        assert!(is_listed && !is_child_listed);
        assert_eq!(log.title.as_deref(), Some("調べて"));
        assert_eq!(log.cwd.as_deref(), Some(Path::new("/w")));
        // 親が待っている間も、サブエージェントが書いていれば進んでいる。
        assert_eq!(Some(log.last_io), modified_at(child));

        // 会話を開いているプロセス。サブエージェントの記録も、親と同じプロセスが開いている。
        let files = [parent, child].map(|path| fs::File::open(path).unwrap());
        assert_eq!(conversations_of(std::process::id()), ["g1"]);
        drop(files);
        assert!(conversations_of(std::process::id()).is_empty());
    }
}
