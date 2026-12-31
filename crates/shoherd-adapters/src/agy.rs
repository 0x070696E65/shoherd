//! agy（Antigravity CLI）と Antigravity アプリの会話。
//!
//! どちらも `~/.gemini/<アプリ>/` に同じ形で保存する。T3 Code は、動かした agy の会話を自分のフォルダに
//! 保存させる。
//!
//! - `brain/<会話 ID>/.system_generated/logs/transcript.jsonl` — 会話ログ
//! - `conversation_summaries.db` — 作業名、フォルダ、処理中か
//! - `conversations/<会話 ID>.db` — 手順ごとの状態。承認待ちはここだけで分かる
//! - `presence/<会話 ID>.lock` — 会話を開いているプロセスが、開いたままにする。T3 Code の下にはない

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{Map, Value};
use shoherd_core::{Activity, LogFacts, Millis, PendingTool, ToolCall, TurnEnd, first_line};

use crate::discover::{entries, modified_at};
use crate::disk::Stored;
use crate::log::{Parser, parse_time, start_turn};
use crate::process::open_files;
use crate::sqlite::{self, Stamp};
use crate::{HarnessHomes, ProcessInfo};

const TRANSCRIPT: &str = ".system_generated/logs/transcript.jsonl";
/// `steps.status` のうち、利用者の承認か答えを待っているもの
const WAITING: i64 = 9;
/// アプリでプロジェクトを選ばずに始めた会話の `project_id`。フォルダは記録されない
pub(crate) const NO_PROJECT: &str = "outside-of-project";
/// 会話ログに書いてから DB が変わるまでの時間（1秒ほど）より、十分に長い時間
const LAG: Millis = 5_000;

/// 会話を保存しているフォルダ。名前は、DB の `app_data_dir` と同じになる。
pub(crate) fn folders(homes: &HarnessHomes) -> Vec<PathBuf> {
    let own = ["antigravity-cli", "antigravity"].map(|app| homes.gemini.join(app));
    let accounts = |home: &PathBuf| entries(&home.join("userdata/providers/antigravity"), true);
    let t3 = homes
        .t3
        .iter()
        .flat_map(accounts)
        .map(|(account, _)| account.join("antigravity-acp"));
    own.into_iter().chain(t3).collect()
}

/// 会話ログと、その更新時刻。
pub fn transcripts(homes: &HarnessHomes) -> impl Iterator<Item = (PathBuf, Millis)> + use<> {
    let folders = folders(homes).into_iter();
    let conversations = folders.flat_map(|folder| entries(&folder.join("brain"), true));
    conversations.filter_map(|(folder, _)| {
        let path = folder.join(TRANSCRIPT);
        let modified = modified_at(&path)?;
        Some((path, modified))
    })
}

/// 会話ログの場所から、アプリのフォルダの名前と会話 ID を取り出す。
pub fn conversation_of(transcript: &Path) -> Option<(&str, &str)> {
    let folder = transcript.ancestors().nth(3)?;
    let app = folder.ancestors().nth(2)?;
    Some((app.file_name()?.to_str()?, folder.file_name()?.to_str()?))
}

/// アプリのフォルダにある会話の、会話ログの場所。
pub(crate) fn transcript(folder: &Path, id: &str) -> PathBuf {
    folder.join("brain").join(id).join(TRANSCRIPT)
}

/// 会話ログの場所から、アプリのフォルダを取り出す。
pub(crate) fn folder_of(transcript: &Path) -> Option<&Path> {
    transcript.ancestors().nth(5)
}

/// 会話の中身がある DB。
pub(crate) fn conversation_database(transcript: &Path) -> Option<PathBuf> {
    let (_, id) = conversation_of(transcript)?;
    Some(folder_of(transcript)?.join(format!("conversations/{id}.db")))
}

/// 1つの会話を分けて置く場所。どれも、名前が会話 ID で始まる。
pub(crate) const PLACES: [&str; 3] = ["conversations", "brain", NOTES];
const NOTES: &str = "annotations";

/// アプリのフォルダにある、すべての会話。
///
/// 公式の `agy conversations clean` は `brain` を残すが、会話ログもそこにあるので、一緒に扱う。
pub(crate) fn stored(folder: &Path) -> Vec<Stored> {
    let app = folder.file_name().unwrap_or_default().to_string_lossy();
    let mut found: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for place in PLACES {
        let place = folder.join(place);
        let files = entries(&place, false).chain(entries(&place, true));
        let mut paths: Vec<_> = files.map(|(path, _)| path).collect();
        // 先頭を会話の名前に使う。使用中に増える `.db-wal` より、`.db` を先にする。
        paths.sort_unstable();
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let id = name.split('.').next().unwrap_or_default();
            // 会話のほかのものが置かれても、巻き込まない。
            if id.len() == 36 {
                found.entry(id.to_owned()).or_default().push(path);
            }
        }
    }
    // 会話が消えた後に残った、注釈だけのもの。
    found.retain(|_, paths| {
        let is_note = |path: &PathBuf| path.parent().is_some_and(|place| place.ends_with(NOTES));
        !paths.iter().all(is_note)
    });
    // 読めなければ、場所と親が分からないまま数える。
    let summaries = folder.join("conversation_summaries.db");
    let mut places = sqlite::read_any(&summaries, |db| read_places(db, &app)).unwrap_or_default();
    let stored = found.into_iter().map(|(id, paths)| {
        let Listed {
            title,
            place: (cwd, has_no_project),
            parent,
        } = places.remove(&id).unwrap_or_default();
        Stored {
            title,
            id,
            cwd,
            has_no_project,
            parent,
            paths,
            ..Stored::default()
        }
    });
    stored.collect()
}

/// フォルダと、プロジェクトを選ばずに始めたか。
type Place = (Option<PathBuf>, bool);

fn place_of(folders: &str, project: &str) -> Place {
    let cwd = first_folder(folders);
    let has_no_project = cwd.is_none() && project == NO_PROJECT;
    (cwd, has_no_project)
}

#[derive(Default)]
struct Listed {
    title: Option<String>,
    place: Place,
    parent: Option<String>,
}

/// 会話ごとの、題名、場所、親。
fn read_places(db: &Connection, app: &str) -> rusqlite::Result<HashMap<String, Listed>> {
    let mut query = db.prepare(
        "SELECT conversation_id, workspace_uris, parent_conversation_id, project_id, title
         FROM conversation_summaries WHERE app_data_dir IN ('', ?)",
    )?;
    let rows = query.query_map([app], |row| {
        let folders: String = row.get(1)?;
        let parent: Option<String> = row.get(2)?;
        let project: String = row.get(3)?;
        let title: Option<String> = row.get(4)?;
        let listed = Listed {
            title: title.filter(|title| !title.trim().is_empty()),
            place: place_of(&folders, &project),
            parent: parent.filter(|id| !id.is_empty()),
        };
        Ok((row.get(0)?, listed))
    })?;
    rows.collect()
}

/// 会話を開くことがあるプロセスか。
pub fn is_agy(process: &ProcessInfo) -> bool {
    let program = process.args.first().map(String::as_str).unwrap_or_default();
    process.name == "agy"
        || (process.name.starts_with("language_server")
            && program.to_lowercase().contains("antigravity"))
}

/// プロセスが動かしている会話。
pub(crate) fn conversations_of(pid: u32) -> Vec<String> {
    let files = open_files(pid);
    let running: HashSet<_> = files.iter().filter_map(|path| running(path)).collect();
    running.into_iter().map(str::to_owned).collect()
}

/// 開いているファイルから、動かしている会話が分かれば返す。
///
/// Antigravity のアプリは、起動すると CLI の過去の会話の DB も、読むためにすべて開く。そのため、
/// DB で決めるのは、ロックを作らない T3 Code の下だけにする。
fn running(file: &Path) -> Option<&str> {
    let folder = file.parent()?;
    let is_in = |name: &str, kind: &str| {
        folder.file_name().is_some_and(|folder| folder == name)
            && file.extension().is_some_and(|extension| extension == kind)
    };
    let is_running = is_in("presence", "lock")
        || (is_in("conversations", "db") && !folder.with_file_name("presence").is_dir());
    is_running.then(|| file.file_stem()?.to_str())?
}

#[derive(Debug, Default)]
pub struct AgyParser {
    facts: LogFacts,
    /// 最後の行で処理が終わったか
    just_ended: bool,
}

/// 会話ログの1行。
#[derive(Deserialize)]
pub(crate) struct Step {
    pub step_index: Option<u64>,
    #[serde(rename = "type")]
    pub kind: String,
    status: String,
    pub created_at: Option<String>,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub thinking: String,
    #[serde(default)]
    pub tool_calls: Vec<Call>,
    pub model: Option<String>,
    pub error_code: Option<Value>,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

impl Step {
    /// この応答までの、コンテキストの量。
    pub fn context_tokens(&self) -> Option<u64> {
        let tokens = self.input_tokens + self.cache_read_tokens + self.output_tokens;
        (tokens > 0).then_some(tokens)
    }
}

#[derive(Deserialize)]
pub(crate) struct Call {
    pub name: String,
    /// 値は、JSON をもう一度文字列にしたもの
    #[serde(default)]
    pub args: Map<String, Value>,
}

impl Call {
    pub fn arg(&self, name: &str) -> Option<String> {
        let text = self.args.get(name)?.as_str()?;
        let inner = serde_json::from_str::<String>(text);
        let value = inner.unwrap_or_else(|_| text.to_owned());
        (!value.is_empty()).then_some(value)
    }

    fn question(&self) -> Option<String> {
        if self.name != "ask_question" {
            return None;
        }
        let questions: Option<Value> = self
            .arg("questions")
            .and_then(|text| serde_json::from_str(&text).ok());
        let first = questions.as_ref().map(|all| &all[0]["question"]);
        Some(first.and_then(Value::as_str).unwrap_or_default().to_owned())
    }

    /// 変更するファイル。
    fn target(&self) -> Option<String> {
        let edits = ["write", "replace", "edit"];
        let is_edit = edits.iter().any(|word| self.name.contains(word));
        let path = self.arg("TargetFile").or_else(|| self.arg("Path"));
        path.filter(|_| is_edit)
    }

    pub fn summary(&self) -> ToolCall {
        const DETAILS: [&str; 11] = [
            "CommandLine",
            "TargetFile",
            "AbsolutePath",
            "Path",
            "Query",
            "Pattern",
            "DirectoryPath",
            "query",
            "Url",
            "toolSummary",
            "toolAction",
        ];
        let detail = DETAILS.iter().find_map(|name| self.arg(name));
        ToolCall {
            name: self.name.clone(),
            detail: detail.and_then(|text| Some(text.lines().next()?.trim().to_owned())),
        }
    }
}

impl Parser for AgyParser {
    fn facts(&self) -> &LogFacts {
        &self.facts
    }

    fn facts_mut(&mut self) -> &mut LogFacts {
        &mut self.facts
    }

    fn push(&mut self, line: &[u8]) {
        let Ok(step) = serde_json::from_slice::<Step>(line) else {
            return;
        };
        let Some(at) = step.created_at.as_deref().and_then(parse_time) else {
            return;
        };
        self.just_ended = false;
        let facts = &mut self.facts;
        facts.last_io = at;
        if step.kind == "USER_INPUT" {
            start_turn(facts, Some(at));
            let text = request(&step.content);
            if facts.first_prompt.is_none() {
                facts.first_prompt = first_line(text).map(str::to_owned);
            }
            return;
        }
        if step.status == "CANCELED" {
            return self.end(at, TurnEnd::Interrupted);
        }
        if step.kind != "PLANNER_RESPONSE" {
            // 手順は、頼んだ順に結果が書かれる。
            if step.kind != "SYSTEM_MESSAGE" && !facts.pending.is_empty() {
                facts.pending.remove(0);
            }
            // 失敗を受けて続けることも、そこで終わることもある。続くなら DB は処理中のままになる。
            if step.status == "ERROR"
                && let Some(turn) = &mut facts.turn
            {
                turn.ended = Some((at, TurnEnd::Failed));
            }
            return;
        }

        facts.context_tokens = step.context_tokens().or(facts.context_tokens);
        if !step.content.trim().is_empty() {
            facts.last_text = Some(step.content);
        }
        facts.pending.clear();
        if step.tool_calls.is_empty() {
            let failed = step.status == "ERROR";
            let end = if failed {
                TurnEnd::Failed
            } else {
                TurnEnd::Normal
            };
            return self.end(at, end);
        }
        if let Some(turn) = &mut facts.turn {
            turn.ended = None;
        }
        for call in step.tool_calls {
            let summary = call.summary();
            facts.last_tool = Some(summary.clone());
            facts.edited_files.extend(call.target().map(PathBuf::from));
            facts.pending.push(PendingTool {
                id: String::new(),
                question: call.question(),
                needs_approval: false,
                call: summary,
                started_at: at,
                timeout: None,
            });
        }
    }

    /// 行にある時刻は手順の始まりなので、終わりは最後に書かれた時刻から分かる。
    fn finish(&mut self, path: &Path, modified_at: Millis) {
        if let Some((app, id)) = conversation_of(path) {
            self.facts.session_id = id.to_owned();
            self.facts.launcher = Some(app.to_owned());
        }
        self.facts.last_io = self.facts.last_io.max(modified_at);
        let turn = self.facts.turn.as_mut().filter(|_| self.just_ended);
        // 終わった後に別の行が増えても、終わった時刻は変えない。変えると、もう一度知らせてしまう。
        if let Some((at, _)) = turn.and_then(|turn| turn.ended.as_mut()) {
            *at = (*at).max(modified_at);
        }
    }
}

impl AgyParser {
    fn end(&mut self, at: Millis, end: TurnEnd) {
        self.just_ended = true;
        self.facts.pending.clear();
        if let Some(turn) = &mut self.facts.turn {
            turn.ended = Some((at, end));
        }
    }
}

/// 利用者が書いた部分。前後に、時刻や設定の変更などが付いている。
fn request(content: &str) -> &str {
    split_request(content)
        .map_or(content, |(text, _)| text)
        .trim()
}

/// 利用者が書いた部分と、その後ろに付いた文。
pub(crate) fn split_request(content: &str) -> Option<(&str, &str)> {
    let (_, rest) = content.split_once("<USER_REQUEST>")?;
    rest.split_once("</USER_REQUEST>")
}

/// 会話ログにはない、会話の情報。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgyConversation {
    pub title: Option<String>,
    pub cwd: Option<PathBuf>,
    /// プロジェクトを選ばずに始めた
    pub has_no_project: bool,
    pub is_subagent: bool,
    /// 処理中か。前のプロセスが途中で終わると、`true` のまま残る
    pub running: bool,
    /// 処理は終わったが、裏の処理の結果が出れば自分で再開する
    pub background: bool,
    /// 承認か答えを待っている
    pub waiting: bool,
}

impl AgyConversation {
    /// 会話ログから分かったことを補い、処理中か（分からなければ `None`）を返す。
    ///
    /// 会話ログには、途中の発言も最後の返事と同じ形で残る。DB は少し遅れて変わる。
    /// 両方が終わったと言うまで、処理中として扱う（specs/AgyTurn.tla）。
    pub fn complete(&self, log: &mut LogFacts, has_exited: bool, now: Millis) -> Option<Activity> {
        log.title.clone_from(&self.title);
        log.cwd.clone_from(&self.cwd);
        if !self.running {
            // 返事が始まる前に止めると、会話ログには何も残らない。
            let is_settled = now - log.last_io >= LAG;
            if let Some(turn) = log.turn.as_mut().filter(|_| is_settled) {
                turn.ended
                    .get_or_insert((log.last_io, TurnEnd::Interrupted));
            }
            return None;
        }
        if let Some(turn) = log.turn.as_mut().filter(|_| !has_exited)
            && matches!(turn.ended, Some((_, TurnEnd::Normal | TurnEnd::Failed)))
        {
            turn.ended = None;
        }
        Some(if self.waiting {
            Activity::Asking { since: None }
        } else {
            Activity::Busy
        })
    }
}

/// DB が変わったときだけ読み直す。読めない間は、最後に読めた内容を使う。
#[derive(Debug, Default)]
pub struct AgyReader {
    stamps: HashMap<PathBuf, Stamp>,
    conversations: HashMap<PathBuf, HashMap<String, AgyConversation>>,
}

impl AgyReader {
    /// 会話ログの場所から、その会話の情報を引く。
    pub fn conversation(&self, transcript: &Path) -> Option<&AgyConversation> {
        let (_, id) = conversation_of(transcript)?;
        let app = folder_of(transcript)?;
        self.conversations.get(app)?.get(id)
    }

    pub fn refresh(&mut self, homes: &HarnessHomes) {
        for folder in folders(homes) {
            let app = folder.file_name().unwrap_or_default().to_string_lossy();
            let summaries = folder.join("conversation_summaries.db");
            if self.is_changed(&summaries)
                && let Ok(found) = sqlite::read_any(&summaries, |db| read_summaries(db, &app))
            {
                self.conversations.insert(folder.clone(), found);
                self.stamps
                    .insert(summaries.clone(), sqlite::stamp(&summaries));
            }
            for (id, one) in self.conversations.entry(folder.clone()).or_default() {
                let steps = folder.join("conversations").join(format!("{id}.db"));
                one.waiting = one.running
                    && sqlite::is_open(&steps)
                    && sqlite::read_open(&steps, last_status)
                        .is_ok_and(|last| last == Some(WAITING));
            }
        }
    }

    fn is_changed(&self, path: &Path) -> bool {
        self.stamps.get(path) != Some(&sqlite::stamp(path))
    }
}

fn last_status(db: &Connection) -> rusqlite::Result<Option<i64>> {
    let query = "SELECT status FROM steps ORDER BY idx DESC LIMIT 1";
    db.query_row(query, [], |row| row.get(0)).optional()
}

fn read_summaries(
    db: &Connection,
    app: &str,
) -> rusqlite::Result<HashMap<String, AgyConversation>> {
    // アプリの DB には、CLI から取り込んだ会話も並ぶ。
    let mut query = db.prepare(
        "SELECT conversation_id, title, workspace_uris, status, not_fully_idle,
                parent_conversation_id <> '' OR nesting_depth > 0, project_id
         FROM conversation_summaries WHERE app_data_dir IN ('', ?)",
    )?;
    let rows = query.query_map([app], |row| {
        let title: String = row.get(1)?;
        let folders: String = row.get(2)?;
        let status: String = row.get(3)?;
        let project: String = row.get(6)?;
        let running = !matches!(
            status.as_str(),
            "" | "CASCADE_RUN_STATUS_IDLE" | "CASCADE_RUN_STATUS_UNSPECIFIED"
        );
        let (cwd, has_no_project) = place_of(&folders, &project);
        let conversation = AgyConversation {
            title: (!title.trim().is_empty()).then_some(title),
            cwd,
            has_no_project,
            is_subagent: row.get(5)?,
            running,
            background: !running && row.get(4)?,
            waiting: false,
        };
        Ok((row.get(0)?, conversation))
    })?;
    rows.collect()
}

/// `["file:///a%20b"]` の最初のフォルダ。
fn first_folder(uris: &str) -> Option<PathBuf> {
    let uris: Vec<String> = serde_json::from_str(uris).ok()?;
    let path = uris.first()?.strip_prefix("file://")?;
    let mut bytes = Vec::new();
    let mut rest = path.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        let code = after
            .get(..2)
            .and_then(|code| std::str::from_utf8(code).ok());
        let decoded = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        match decoded.filter(|_| *byte == b'%') {
            Some(decoded) => {
                bytes.push(decoded);
                rest = &after[2..];
            }
            None => {
                bytes.push(*byte);
                rest = after;
            }
        }
    }
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const LOG: &str = "/g/antigravity-cli/brain/c1/.system_generated/logs/transcript.jsonl";

    /// `time` は 2026-12-24T01:00 からの秒
    fn step(kind: &str, status: &str, time: u32, rest: &str) -> String {
        format!(
            r#"{{"type":"{kind}","status":"{status}","created_at":"2026-12-24T01:00:{time:02}Z"{rest}}}"#
        )
    }

    fn at(second: i64) -> Millis {
        parse_time("2026-12-24T01:00:00Z").unwrap() + second * 1000
    }

    fn call(time: u32, name: &str, args: &str) -> String {
        let calls = format!(r#","tool_calls":[{{"name":"{name}","args":{args}}}]"#);
        step("PLANNER_RESPONSE", "DONE", time, &calls)
    }

    fn read(lines: &[String]) -> AgyParser {
        let mut parser = AgyParser::default();
        for line in lines {
            parser.push(line.as_bytes());
        }
        parser
    }

    fn prompt() -> String {
        let content = r"<USER_REQUEST>\n一覧を直して\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\n時刻\n</ADDITIONAL_METADATA>";
        step(
            "USER_INPUT",
            "DONE",
            0,
            &format!(r#","content":"{content}""#),
        )
    }

    #[test]
    fn a_turn_starts_with_a_request_and_ends_with_a_reply() {
        let edit = r#"{"TargetFile":"\"/w/a.rs\"","toolSummary":"\"直す\""}"#;
        let mut parser = read(&[
            prompt(),
            call(1, "replace_file_content", edit),
            step("GENERIC", "DONE", 2, ""),
            call(3, "run_command", r#"{"CommandLine":"\"pnpm test\""}"#),
        ]);
        let facts = parser.facts();
        assert_eq!(facts.first_prompt.as_deref(), Some("一覧を直して"));
        assert!(facts.edited_files.contains(Path::new("/w/a.rs")));
        assert_eq!(facts.pending.len(), 1);
        let tool = facts.last_tool.as_ref().unwrap();
        assert_eq!(tool.detail.as_deref(), Some("pnpm test"));
        let turn = facts.turn.as_ref().unwrap();
        assert_eq!((turn.started_at, &turn.ended), (Some(at(0)), &None));

        parser.push(step("GENERIC", "DONE", 4, "").as_bytes());
        let reply = r#","content":"直しました。","input_tokens":10,"cache_read_tokens":20,"output_tokens":3"#;
        parser.push(step("PLANNER_RESPONSE", "DONE", 5, reply).as_bytes());
        parser.finish(Path::new(LOG), at(9));
        let facts = parser.facts();
        assert_eq!(facts.session_id, "c1");
        assert_eq!(facts.launcher.as_deref(), Some("antigravity-cli"));
        assert_eq!(facts.last_text.as_deref(), Some("直しました。"));
        assert_eq!(facts.context_tokens, Some(33));
        assert!(facts.pending.is_empty());
        let ended = |parser: &AgyParser| parser.facts().turn.clone().unwrap().ended;
        assert_eq!(ended(&parser), Some((at(9), TurnEnd::Normal)));

        // 終わった後に増えた行で、同じ完了をもう一度知らせない。
        parser.push(step("CHECKPOINT", "DONE", 20, "").as_bytes());
        parser.finish(Path::new(LOG), at(21));
        assert_eq!(ended(&parser), Some((at(9), TurnEnd::Normal)));
    }

    #[test]
    fn questions_and_cancellations_are_recognized() {
        let args = r#"{"questions":"[{\"question\":\"どちらにしますか？\"}]"}"#;
        let mut parser = read(&[prompt(), call(1, "ask_question", args)]);
        let question = parser.facts().pending[0].question.as_deref();
        assert_eq!(question, Some("どちらにしますか？"));

        let mut ended_by = |status: &str| {
            parser.push(step("GENERIC", status, 2, "").as_bytes());
            parser.facts().turn.clone().unwrap().ended
        };
        assert_eq!(ended_by("ERROR"), Some((at(2), TurnEnd::Failed)));
        assert_eq!(ended_by("CANCELED"), Some((at(2), TurnEnd::Interrupted)));
        assert!(parser.facts().pending.is_empty());
    }

    fn database(path: &Path, schema: &str) -> Connection {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = Connection::open(path).unwrap();
        db.execute_batch(&format!("PRAGMA journal_mode = WAL; {schema}"))
            .unwrap();
        db
    }

    #[test]
    fn details_are_read_from_the_databases() {
        let dir = tempfile::tempdir().unwrap();
        let homes = crate::disk::tests::homes(dir.path());
        let app = homes.gemini.join("antigravity-cli");
        let db = database(
            &app.join("conversation_summaries.db"),
            "CREATE TABLE conversation_summaries (conversation_id, title, workspace_uris, status,
               not_fully_idle, parent_conversation_id, nesting_depth, app_data_dir, project_id);
             INSERT INTO conversation_summaries VALUES
               ('c1', '一覧を直す', '[\"file:///w/a%20b\"]', 'CASCADE_RUN_STATUS_RUNNING', 1, '', 0, 'antigravity-cli', 'default-cli-project'),
               ('c2', '', '', 'CASCADE_RUN_STATUS_IDLE', 1, 'c1', 1, '', 'outside-of-project'),
               ('c3', '', '', '', 0, '', 0, 'antigravity', '');",
        );
        let steps = database(
            &app.join("conversations/c1.db"),
            "CREATE TABLE steps (idx, status); INSERT INTO steps VALUES (0, 3), (1, 9);",
        );
        let log = |id: &str| app.join("brain").join(id).join(TRANSCRIPT);
        let mut reader = AgyReader::default();
        reader.refresh(&homes);
        let first = reader.conversation(&log("c1")).unwrap();
        assert_eq!(first.title.as_deref(), Some("一覧を直す"));
        assert_eq!(first.cwd.as_deref(), Some(Path::new("/w/a b")));
        assert!(first.running && first.waiting && !first.background);
        assert!(!first.has_no_project);
        let second = reader.conversation(&log("c2")).unwrap();
        assert!(second.is_subagent && second.background && !second.running);
        assert_eq!((&second.title, &second.cwd), (&None, &None));
        assert!(second.has_no_project);
        // ほかのアプリから取り込んだ行は使わない。
        assert_eq!(reader.conversation(&log("c3")), None);

        // 承認すると、一覧の DB は変わらずに手順だけが進む。
        steps
            .execute_batch("UPDATE steps SET status = 2 WHERE idx = 1")
            .unwrap();
        reader.refresh(&homes);
        assert!(!reader.conversation(&log("c1")).unwrap().waiting);

        // T3 Code から動かしたものは、T3 Code のフォルダにある。
        let t3 = homes.t3[0].join("userdata/providers/antigravity/a/antigravity-acp");
        let copy = t3.join("conversation_summaries.db");
        fs::create_dir_all(&t3).unwrap();
        db.execute("VACUUM INTO ?", [copy.to_str().unwrap()])
            .unwrap();
        let nested = t3.join("brain/c2").join(TRANSCRIPT);
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::write(&nested, "").unwrap();
        reader.refresh(&homes);
        assert!(reader.conversation(&nested).unwrap().is_subagent);
        let found: Vec<_> = transcripts(&homes).map(|(path, _)| path).collect();
        assert_eq!(found, [nested]);

        // 終了して DB が閉じられた後も、最後の状態を読む。
        db.execute_batch("UPDATE conversation_summaries SET status = 'CASCADE_RUN_STATUS_IDLE'")
            .unwrap();
        drop((db, steps));
        reader.refresh(&homes);
        assert!(!reader.conversation(&log("c1")).unwrap().running);
    }

    /// Antigravity のアプリは、CLI の会話の DB を読むためだけに開く。
    #[test]
    fn a_database_opened_beside_locks_is_not_a_running_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let file = |path: &str| dir.path().join(path);
        std::fs::create_dir_all(file("antigravity-cli/presence")).unwrap();
        assert_eq!(running(&file("antigravity-cli/presence/a.lock")), Some("a"));
        assert_eq!(running(&file("antigravity-cli/conversations/a.db")), None);
        // T3 Code の下には、ロックがない。
        assert_eq!(
            running(&file("antigravity-acp/conversations/a.db")),
            Some("a")
        );
        assert_eq!(
            running(&file("antigravity-acp/conversations/a.db-wal")),
            None
        );
        assert_eq!(running(&file("antigravity-acp/a.db")), None);
    }

    #[test]
    fn only_processes_of_antigravity_are_inspected() {
        let process = |name: &str, program: &str| ProcessInfo {
            name: name.into(),
            args: vec![program.into()],
            ..ProcessInfo::default()
        };
        let server = "/Applications/Antigravity.app/Contents/Resources/bin/language_server";
        assert!(is_agy(&process("agy", "agy")));
        assert!(is_agy(&process("language_server", server)));
        assert!(!is_agy(&process(
            "language_server",
            "/opt/other/language_server"
        )));
        assert!(!is_agy(&process("zsh", "zsh")));
    }
}
