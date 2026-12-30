//! OpenCode の会話。
//!
//! すべての会話を、1つの SQLite（`~/.local/share/opencode/opencode.db`）に保存する。会話を動かすのは、
//! 画面とは別の1つのサーバーで、DB もサーバーだけが開く。会話ごとのファイルがないので、
//! `<DB>/<会話 ID>` を会話の場所として扱う。
//!
//! - `session_v2` — 作業名、フォルダ、親の会話、処理の始まりと終わり
//! - `session_message` — 指示、応答ごとのトークン数、圧縮、処理の終わり
//! - `session_part` — 発言とツール。ツールの状態が変わるたびに、同じ行が書き換わる
//!
//! エージェントメモリは DB でなく、`files/memory/` に置く。
//!
//! 許可を求めていることは、サーバーの中だけにあり、DB には書かれない。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Row};
use serde::Deserialize;
use serde_json::Value;
use shoherd_core::{
    Harness, LimitKind, LogFacts, Millis, PendingTool, ToolCall, Turn, TurnEnd, first_line,
};

use crate::ProcessInfo;
use crate::disk::{Memory, Size, Stored, files_in};
use crate::grok::tool_detail;
use crate::process::open_files;
use crate::sqlite::{self, Stamp};

/// 画面とサーバーの、プロセスの名前
pub(crate) const OPENCODE: &str = "opencode";
const DATABASE: &str = "opencode.db";
const QUESTION: &str = "question";
/// 設定によって、動かす前に許可を求めるツール。すぐに終わるか、別のプロセスを動かすものだけを選ぶ。
/// Web を読むものなどは、待っているのか、時間がかかっているのかを見分けられない
const APPROVED: [&str; 7] = ["shell", "edit", "write", "patch", "read", "glob", "grep"];
/// 裏のサブエージェントが終わってから、親が次の処理を始めるまでの時間より、十分に長い時間
const LAG: Millis = 5_000;

/// `data` は、OpenCode のデータのフォルダ。
pub fn database(data: &Path) -> PathBuf {
    data.join(DATABASE)
}

/// 会話の場所から、DB と会話 ID を取り出す。
pub(crate) fn split(place: &Path) -> Option<(&Path, &str)> {
    Some((place.parent()?, place.file_name()?.to_str()?))
}

/// 画面、サーバー、コマンドを動かす `opencode-pty` のどれかのプロセスか。
pub fn is_opencode(process: &ProcessInfo) -> bool {
    process.name.starts_with(OPENCODE)
}

/// プロセスが開いている DB。会話を動かしているプロセスだけが開く。
pub(crate) fn databases_of(pid: u32) -> Vec<String> {
    let is_database = |path: &PathBuf| path.file_name().is_some_and(|name| name == DATABASE);
    let files = open_files(pid).into_iter().filter(is_database);
    let found: HashSet<_> = files.map(|path| path.display().to_string()).collect();
    found.into_iter().collect()
}

/// DB を読む。まだ1度も使っていなければ、空になる。
pub(crate) fn read<T: Default>(
    db: &Path,
    read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> std::io::Result<T> {
    if !db.exists() {
        return Ok(T::default());
    }
    sqlite::read_any(db, read).map_err(std::io::Error::other)
}

/// 会話の数。サブエージェントの会話は除く。
pub(crate) fn count(db: &Path) -> std::io::Result<u64> {
    let sql = "SELECT count(*) FROM session_v2 WHERE parent_id IS NULL";
    let found = read(db, |db| db.query_row(sql, [], |row| row.get::<_, i64>(0)))?;
    Ok(u64::try_from(found).unwrap_or_default())
}

/// `id` の会話があれば、その最後の更新時刻。サブエージェントの会話は除く。
pub(crate) fn updated_at(db: &Path, id: &str) -> std::io::Result<Option<Millis>> {
    let sql = "SELECT max(time_updated) FROM session_v2 WHERE id = ?1 AND parent_id IS NULL";
    read(db, |db| db.query_row(sql, [id], |row| row.get(0)))
}

/// 保存しているすべての会話。アーカイブしたものも含む。
pub(crate) fn stored(db: &Path) -> std::io::Result<Vec<Stored>> {
    let sql = "SELECT id, directory, parent_id, title, time_updated, \
        (SELECT total(octet_length(data)) FROM session_message WHERE session_id = session_v2.id) + \
        (SELECT total(octet_length(data)) FROM session_part WHERE session_id = session_v2.id) \
        FROM session_v2";
    read(db, |db| {
        let mut query = db.prepare(sql)?;
        let rows = query.query_map([], |row| {
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let bytes = row.get::<_, f64>(5)? as u64;
            Ok(Stored {
                id: row.get(0)?,
                cwd: Some(row.get::<_, String>(1)?.into()),
                parent: row.get(2)?,
                title: row.get(3)?,
                size: Size {
                    bytes,
                    allocated: bytes,
                    files: 0,
                    modified_at: row.get(4)?,
                },
                ..Stored::default()
            })
        })?;
        rows.collect()
    })
}

/// エージェントメモリ。すべてのディレクトリで共通のものが、1つだけある。
///
/// 設定で有効にしたときだけ使われる。プロジェクトごとの覚え書きも、この中の `projects/` に置く。
pub(crate) fn memory(data: &Path) -> Option<Memory> {
    let root = data.join("files");
    let location = root.join("memory");
    let parts = files_in(&location);
    (!parts.is_empty()).then_some(Memory {
        harness: Harness::OpenCode,
        cwd: None,
        is_shared: true,
        location,
        root,
        parts,
    })
}

/// どこかの会社にログインしているか。分からなければ `None`
///
/// 認証の情報が入る表なので、行があるかだけを調べ、中身は読まない。
pub fn is_signed_in(data: &Path) -> Option<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM credential)";
    read(&database(data), |db| {
        db.query_row(sql, [], |row| row.get(0))
    })
    .ok()
}

/// `session_v2` の1行。
#[derive(Debug, Clone, Default, PartialEq)]
struct Head {
    parent: Option<String>,
    cwd: PathBuf,
    title: Option<String>,
    updated_at: Millis,
    busy_at: Option<Millis>,
    idle_at: Option<Millis>,
    outcome: Option<String>,
    is_compacting: bool,
}

impl Head {
    fn read(row: &Row<'_>) -> rusqlite::Result<(String, Self)> {
        let head = Self {
            parent: row.get(1)?,
            cwd: row.get::<_, String>(2)?.into(),
            title: row.get(3)?,
            updated_at: row.get(4)?,
            busy_at: row.get(5)?,
            idle_at: row.get(6)?,
            outcome: row.get(7)?,
            is_compacting: row.get::<_, Option<Millis>>(8)?.is_some(),
        };
        Ok((row.get(0)?, head))
    }

    fn is_open(&self) -> bool {
        self.busy_at > self.idle_at
    }
}

/// `since` より後に動いたか、処理の途中の会話。
fn heads(db: &Connection, since: Millis) -> rusqlite::Result<Vec<(String, Head)>> {
    let mut query = db.prepare(
        "SELECT id, parent_id, directory, title, time_updated, time_busy, time_idle, idle_outcome, \
         time_compacting FROM session_v2 WHERE time_archived IS NULL AND (time_updated >= ?1 \
         OR time_busy >= ?1 OR time_idle >= ?1 OR coalesce(time_busy, 0) > coalesce(time_idle, 0))",
    )?;
    query.query_map([since], Head::read)?.collect()
}

/// 会話の中で、ツールや発言が並ぶ順。
type Order = (i64, i64);

/// 1つの会話の、最後の処理について分かったこと。
#[derive(Debug, Default)]
struct Story {
    head: Head,
    facts: LogFacts,
    /// 終わっていないツール
    running: BTreeMap<Order, PendingTool>,
    /// 最後のツールと、最後の発言の位置
    last: [Option<Order>; 2],
    /// 読んだ行の、最も新しい更新時刻
    seen: Millis,
    /// 処理が終わった理由
    failure: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    text: String,
    tokens: Option<Tokens>,
    error: Option<Failure>,
    /// 圧縮だけにある
    #[serde(default)]
    status: String,
}

#[derive(Deserialize)]
struct Failure {
    #[serde(rename = "type", default)]
    kind: String,
}

/// 1回の依頼のトークン数。`input` に、`cache` は含まない。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Tokens {
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cache: Cache,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub(crate) struct Cache {
    pub read: u64,
    pub write: u64,
}

impl Tokens {
    pub fn sent(self) -> u64 {
        self.input + self.cache.read + self.cache.write
    }

    pub fn total(self) -> u64 {
        self.sent() + self.output + self.reasoning
    }
}

/// `session_part` の `data`。
#[derive(Debug, Deserialize)]
pub(crate) struct Part {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub state: State,
    #[serde(default)]
    pub time: Times,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct State {
    pub status: String,
    pub input: Value,
    pub content: Value,
    pub error: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Times {
    pub created: Option<Millis>,
    pub ran: Option<Millis>,
    pub completed: Option<Millis>,
}

impl Part {
    pub fn is_tool(&self) -> bool {
        self.kind == "tool"
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.state.status.as_str(), "completed" | "error")
    }

    pub fn call(&self) -> ToolCall {
        ToolCall {
            name: self.name.clone(),
            detail: tool_detail(&self.state.input),
        }
    }

    fn pending(&self, created_at: Millis) -> PendingTool {
        let input = &self.state.input;
        let question = input["questions"][0]["question"].as_str();
        let is_running = self.state.status == "running";
        PendingTool {
            id: self.id.clone(),
            call: self.call(),
            started_at: self.time.ran.or(self.time.created).unwrap_or(created_at),
            timeout: input["timeout"].as_i64().filter(|timeout| *timeout > 0),
            // 引数を書いている途中は、まだ聞いていない。
            question: (self.name == QUESTION && is_running)
                .then(|| question.unwrap_or_default().to_owned()),
            needs_approval: is_running && APPROVED.contains(&self.name.as_str()),
        }
    }

    /// 変更したファイル。
    fn changed(&self, cwd: &Path) -> Vec<PathBuf> {
        let input = &self.state.input;
        let paths = match self.name.as_str() {
            "write" | "edit" => ["path", "filePath"]
                .iter()
                .filter_map(|name| input[name].as_str())
                .collect(),
            "patch" => {
                let text = input["patchText"].as_str().unwrap_or_default();
                let marks = ["*** Add File: ", "*** Update File: ", "*** Delete File: "];
                let path = |line| marks.iter().find_map(|mark| str::strip_prefix(line, mark));
                text.lines().filter_map(path).collect()
            }
            _ => Vec::new(),
        };
        paths.into_iter().map(|path| cwd.join(path)).collect()
    }
}

impl Story {
    /// 前に読んだときから変わった分を読む。
    fn update(&mut self, db: &Connection, id: &str, head: Head) -> rusqlite::Result<()> {
        if self.head == head && !head.is_open() {
            return Ok(());
        }
        if self.head.busy_at != head.busy_at || self.facts.session_id.is_empty() {
            let first_prompt = self.facts.first_prompt.take();
            // 処理の始まりより前のものは、前の処理のもの。
            let seen = head.busy_at.unwrap_or_default();
            *self = Self {
                seen,
                ..Self::default()
            };
            self.facts.first_prompt = first_prompt;
            self.facts.context_tokens = tokens_before(db, id, seen)?;
            self.facts.session_id = id.to_owned();
            self.facts.launcher = Some("opencode".to_owned());
        }
        self.facts.title.clone_from(&head.title);
        self.facts.cwd = Some(head.cwd.clone());
        self.facts.is_subagent = head.parent.is_some();
        if head.busy_at.is_some() {
            if self.facts.first_prompt.is_none() {
                self.facts.first_prompt = first_prompt(db, id)?;
            }
            self.read_rows(db, id, &head.cwd)?;
        }
        let is_open = head.is_open();
        self.facts.compacting = is_open && head.is_compacting;
        self.facts.turn = head.busy_at.map(|started_at| Turn {
            started_at: Some(started_at),
            ended: head
                .idle_at
                .filter(|_| !is_open)
                .map(|at| (at, self.end(head.outcome.as_deref()))),
        });
        self.facts.pending = self.running.values().filter(|_| is_open).cloned().collect();
        let times = [head.busy_at, head.idle_at];
        self.facts.last_io = times.into_iter().flatten().fold(self.seen, Millis::max);
        self.head = head;
        Ok(())
    }

    fn end(&self, outcome: Option<&str>) -> TurnEnd {
        let limited = |kind| TurnEnd::Limited {
            kind,
            resets_at: None,
        };
        match (outcome, self.failure.as_deref()) {
            (Some("interrupted"), _) => TurnEnd::Interrupted,
            (Some("failed"), Some("provider.rate-limit")) => limited(LimitKind::Rate),
            (Some("failed"), Some(kind))
                if kind.ends_with("-limit") || kind.ends_with(".quota") =>
            {
                limited(LimitKind::Usage)
            }
            (Some("failed"), _) => TurnEnd::Failed,
            _ => TurnEnd::Normal,
        }
    }

    fn read_rows(&mut self, db: &Connection, id: &str, cwd: &Path) -> rusqlite::Result<()> {
        let since = self.seen;
        let mut query = db.prepare_cached(
            "SELECT type, time_updated, data FROM session_message \
             WHERE session_id = ?1 AND time_updated >= ?2 ORDER BY seq",
        )?;
        let mut rows = query.query((id, since))?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            self.seen = self.seen.max(row.get(1)?);
            let Ok(message) = serde_json::from_slice::<Message>(bytes(row, 2)?) else {
                continue;
            };
            match kind.as_str() {
                "assistant" => {
                    let tokens = message.tokens.map(Tokens::total);
                    let tokens = tokens.filter(|tokens| *tokens > 0);
                    self.facts.context_tokens = tokens.or(self.facts.context_tokens);
                }
                // 圧縮した後の量は、次の応答まで分からない。
                "compaction" if message.status == "completed" => self.facts.context_tokens = None,
                "idle" => self.failure = message.error.map(|error| error.kind),
                _ => {}
            }
        }

        let mut query = db.prepare_cached(
            "SELECT m.seq, p.ordinal, p.time_created, p.time_updated, p.data FROM session_part p \
             JOIN session_message m ON m.id = p.message_id \
             WHERE p.session_id = ?1 AND p.time_updated >= ?2 ORDER BY m.seq, p.ordinal",
        )?;
        let mut rows = query.query((id, since))?;
        while let Some(row) = rows.next()? {
            let order = (row.get(0)?, row.get(1)?);
            self.seen = self.seen.max(row.get(3)?);
            if let Ok(part) = serde_json::from_slice::<Part>(bytes(row, 4)?) {
                self.push(order, &part, row.get(2)?, cwd);
            }
        }
        Ok(())
    }

    fn push(&mut self, order: Order, part: &Part, created_at: Millis, cwd: &Path) {
        let is_last = |last: Option<Order>| last.is_none_or(|last| last <= order);
        let [last_tool, last_text] = &mut self.last;
        if part.is_tool() {
            if is_last(*last_tool) {
                *last_tool = Some(order);
                self.facts.last_tool = Some(part.call());
            }
            if part.has_ended() {
                self.running.remove(&order);
                self.facts.edited_files.extend(part.changed(cwd));
            } else {
                self.running.insert(order, part.pending(created_at));
            }
        } else if part.kind == "text" && !part.text.trim().is_empty() && is_last(*last_text) {
            // 書いている途中は、空のまま。
            *last_text = Some(order);
            self.facts.last_text = Some(part.text.clone());
        }
    }
}

/// 文字の列のまま、写さずに読む。
pub(crate) fn bytes<'a>(row: &'a Row<'_>, index: usize) -> rusqlite::Result<&'a [u8]> {
    Ok(row.get_ref(index)?.as_bytes()?)
}

/// 前の処理を終えたときの、コンテキストの量。
fn tokens_before(db: &Connection, id: &str, at: Millis) -> rusqlite::Result<Option<u64>> {
    let mut query = db.prepare_cached(
        "SELECT type, data FROM session_message WHERE session_id = ?1 AND time_created < ?2 \
         AND type IN ('assistant', 'compaction') ORDER BY seq DESC LIMIT 10",
    )?;
    let mut rows = query.query((id, at))?;
    while let Some(row) = rows.next()? {
        let Ok(message) = serde_json::from_slice::<Message>(bytes(row, 1)?) else {
            continue;
        };
        if row.get_ref(0)?.as_str()? == "compaction" {
            if message.status == "completed" {
                return Ok(None);
            }
            continue;
        }
        let tokens = message.tokens.map(Tokens::total);
        if let Some(tokens) = tokens.filter(|tokens| *tokens > 0) {
            return Ok(Some(tokens));
        }
    }
    Ok(None)
}

fn first_prompt(db: &Connection, id: &str) -> rusqlite::Result<Option<String>> {
    let mut query = db.prepare_cached(
        "SELECT data FROM session_message WHERE session_id = ?1 AND type = 'user' ORDER BY seq LIMIT 1",
    )?;
    let mut rows = query.query([id])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let message = serde_json::from_slice::<Message>(bytes(row, 0)?).ok();
    Ok(message.and_then(|message| first_line(&message.text).map(str::to_owned)))
}

/// 会話の一覧。DB が変わったときだけ読み直す。
#[derive(Default)]
pub struct OpenCodeReader {
    database: PathBuf,
    stamp: Stamp,
    since: Millis,
    stories: HashMap<String, Story>,
}

impl OpenCodeReader {
    /// `since` より後に動いた会話の場所と、分かったこと。サブエージェントのものは、親に含める。
    ///
    /// ほかのアプリが書いている間などで読めなければ、前に読んだものを返す。
    pub fn refresh(
        &mut self,
        database: &Path,
        since: Millis,
        now: Millis,
    ) -> Vec<(PathBuf, LogFacts)> {
        let stamp = sqlite::stamp(database);
        if self.database != database {
            *self = Self {
                database: database.to_owned(),
                ..Self::default()
            };
        }
        // 設定で一覧に出す期間を延ばすと、前は読まなかった会話も要る。
        if self.stamp != stamp || since < self.since {
            // 読む間に書かれたものを次に読めるように、印は先に取る。
            if self.read(since).is_ok() {
                self.stamp = stamp;
                self.since = since;
            }
        }
        let roots = self.stories.iter();
        let roots = roots.filter(|(_, story)| story.head.parent.is_none());
        let found = roots.map(|(id, story)| (database.join(id), self.whole(id, story, now)));
        found.filter(|(_, facts)| facts.last_io >= since).collect()
    }

    fn read(&mut self, since: Millis) -> std::io::Result<()> {
        let stories = &mut self.stories;
        read(&self.database, |db| {
            let heads = heads(db, since)?;
            let ids: HashSet<_> = heads.iter().map(|(id, _)| id.clone()).collect();
            stories.retain(|id, _| ids.contains(id));
            for (id, head) in heads {
                let story = stories.entry(id.clone()).or_default();
                story.update(db, &id, head)?;
            }
            Ok(())
        })?;
        if !self.database.exists() {
            self.stories.clear();
        }
        Ok(())
    }

    /// 動いているサブエージェントのことを、親に加える。
    fn whole(&self, id: &str, root: &Story, now: Millis) -> LogFacts {
        let mut facts = root.facts.clone();
        let mut parents = vec![(id, root)];
        let mut known = HashSet::from([id]);
        while let Some((id, parent)) = parents.pop() {
            for (child_id, child) in &self.stories {
                if child.head.parent.as_deref() != Some(id) || !known.insert(child_id) {
                    continue;
                }
                parents.push((child_id, child));
                if !is_working(&child.head, &parent.head, now) {
                    continue;
                }
                facts.last_io = facts.last_io.max(child.facts.last_io);
                facts.pending.extend(child.facts.pending.iter().cloned());
                let started_at = child.head.busy_at.unwrap_or_default();
                facts.background_agents.insert(child_id.clone(), started_at);
            }
        }
        // 許可を待っているものを、後ろの1つから選べるようにする。
        facts
            .pending
            .sort_by_key(|tool| (tool.needs_approval, tool.started_at));
        facts
    }
}

/// サブエージェントが動いているか。終わった後も、親がその結果を受け取るまでは、動いているとみなす。
fn is_working(child: &Head, parent: &Head, now: Millis) -> bool {
    let is_unread = |at| Some(at) > parent.idle_at.max(parent.busy_at) && now - at < LAG;
    child.is_open() || (!parent.is_open() && child.idle_at.is_some_and(is_unread))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use shoherd_core::Turn;

    /// OpenCode 2.6.7 の DB のうち、読む列だけのもの。
    pub struct Fake {
        dir: tempfile::TempDir,
        db: Connection,
    }

    impl Fake {
        pub fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let db = Connection::open(dir.path().join(DATABASE)).unwrap();
            db.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL,
                   title TEXT, time_updated INTEGER NOT NULL, time_busy INTEGER, time_idle INTEGER,
                   idle_outcome TEXT, time_compacting INTEGER, time_archived INTEGER);
                 CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                   seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
                 CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER,
                   type TEXT, time_created INTEGER, time_updated INTEGER, data TEXT,
                   PRIMARY KEY (message_id, ordinal));
                 CREATE TABLE instruction_blob (hash TEXT PRIMARY KEY, value TEXT);
                 CREATE TABLE instruction_state (session_id TEXT PRIMARY KEY, current_values TEXT);",
            )
            .unwrap();
            Self { dir, db }
        }

        pub fn database(&self) -> PathBuf {
            self.dir.path().join(DATABASE)
        }

        pub fn place(&self, id: &str) -> PathBuf {
            self.database().join(id)
        }

        pub fn session(&self, id: &str, parent: Option<&str>, busy: Millis, idle: Option<Millis>) {
            self.db
                .execute(
                    "INSERT OR REPLACE INTO session_v2 VALUES (?1, ?2, '/w', NULL, ?3, ?3, ?4, \
                     CASE WHEN ?4 IS NULL THEN NULL ELSE 'succeeded' END, NULL, NULL)",
                    (id, parent, busy, idle),
                )
                .unwrap();
        }

        fn set(&self, id: &str, column: &str, value: impl rusqlite::ToSql) {
            let sql = format!("UPDATE session_v2 SET {column} = ?2 WHERE id = ?1");
            self.db.execute(&sql, (id, value)).unwrap();
        }

        pub fn message(&self, session: &str, seq: i64, kind: &str, at: Millis, data: &Value) {
            self.db
                .execute(
                    "INSERT OR REPLACE INTO session_message VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                    (
                        format!("{session}-{seq}"),
                        session,
                        kind,
                        seq,
                        at,
                        data.to_string(),
                    ),
                )
                .unwrap();
        }

        pub fn part(&self, session: &str, seq: i64, ordinal: i64, at: Millis, data: &Value) {
            let (message, kind) = (format!("{session}-{seq}"), data["type"].as_str());
            self.db
                .execute(
                    "INSERT OR REPLACE INTO session_part VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                    (message, session, ordinal, kind, at, data.to_string()),
                )
                .unwrap();
        }

        pub fn instruct(&self, session: &str, key: &str, value: &Value) {
            self.db
                .execute(
                    "INSERT INTO instruction_blob VALUES (?1, ?2)",
                    (key, value.to_string()),
                )
                .unwrap();
            self.db
                .execute(
                    "INSERT INTO instruction_state VALUES (?1, json_object(?2, ?2)) ON CONFLICT DO \
                     UPDATE SET current_values = json_set(current_values, '$.\"' || ?2 || '\"', ?2)",
                    (session, key),
                )
                .unwrap();
        }
    }

    /// 応答。`input` のほかに、使い回した100と、受け取った5がある。
    pub fn assistant(created: Millis, ended: Option<Millis>, input: u64) -> Value {
        let mut data = json!({"time": {"created": created}, "model": {"id": "m1"}});
        if let Some(ended) = ended {
            data["time"]["streamed"] = ended.into();
            data["tokens"] = json!({"input": input, "output": 5, "cache": {"read": 100}});
        }
        data
    }

    pub fn tool(name: &str, status: &str, input: &Value, at: Millis) -> Value {
        let mut data = json!({"type": "tool", "id": format!("call-{at}"), "name": name,
            "state": {"status": status, "input": input}, "time": {"created": at, "ran": at}});
        if status == "completed" {
            data["time"]["completed"] = (at + 100).into();
            data["state"]["content"] = json!([{"type": "text", "text": "結果"}]);
        }
        data
    }

    fn only(reader: &mut OpenCodeReader, fake: &Fake, now: Millis) -> LogFacts {
        let mut found = reader.refresh(&fake.database(), 0, now);
        assert_eq!(found.len(), 1);
        found.remove(0).1
    }

    #[test]
    fn a_turn_is_followed_from_start_to_end() {
        let fake = Fake::new();
        let mut reader = OpenCodeReader::default();
        fake.session("a", None, 1000, None);
        fake.message("a", 1, "user", 1000, &json!({"text": "\n直して\n急ぎ"}));
        fake.message("a", 2, "assistant", 1100, &assistant(1100, None, 0));
        let run = json!({"command": "pnpm test", "timeout": 5000});
        fake.part("a", 2, 0, 1200, &tool("shell", "running", &run, 1200));

        let facts = only(&mut reader, &fake, 2000);
        assert_eq!(facts.session_id, "a");
        assert_eq!(facts.first_prompt.as_deref(), Some("直して"));
        let open = Turn {
            started_at: Some(1000),
            ended: None,
        };
        assert_eq!(facts.turn, Some(open));
        assert_eq!(facts.last_io, 1200);
        let [waiting] = &facts.pending[..] else {
            panic!("終わっていないツールは1つ");
        };
        assert!(waiting.needs_approval);
        assert_eq!((waiting.started_at, waiting.timeout), (1200, Some(5000)));
        assert_eq!(waiting.call.detail.as_deref(), Some("pnpm test"));

        // 同じ行が書き換わる。
        fake.part("a", 2, 0, 1300, &tool("shell", "completed", &run, 1200));
        let file = json!({"path": "src/a.rs"});
        fake.part("a", 2, 1, 1350, &tool("write", "completed", &file, 1340));
        fake.message("a", 2, "assistant", 1400, &assistant(1100, Some(1250), 900));
        fake.part("a", 3, 0, 1500, &json!({"type": "text", "text": ""}));
        fake.message("a", 3, "assistant", 1500, &assistant(1500, None, 0));
        let facts = only(&mut reader, &fake, 2000);
        assert!(facts.pending.is_empty());
        assert_eq!(facts.context_tokens, Some(1005));
        assert!(facts.edited_files.contains(Path::new("/w/src/a.rs")));
        assert_eq!(facts.last_text, None, "書いている途中");

        fake.part("a", 3, 0, 1600, &json!({"type": "text", "text": "直した"}));
        fake.session("a", None, 1000, Some(1700));
        let facts = only(&mut reader, &fake, 2000);
        assert_eq!(facts.turn.unwrap().ended, Some((1700, TurnEnd::Normal)));
        assert_eq!(facts.last_text.as_deref(), Some("直した"));

        // 次の処理に、前の処理のものを持ち越さない。
        fake.session("a", None, 3000, Some(1700));
        fake.message("a", 4, "user", 3000, &json!({"text": "次"}));
        let facts = only(&mut reader, &fake, 3100);
        assert!(facts.edited_files.is_empty() && facts.last_text.is_none());
        assert!(facts.last_tool.is_none());
        assert_eq!(facts.first_prompt.as_deref(), Some("直して"));
        assert_eq!(facts.context_tokens, Some(1005));
        assert_eq!(facts.turn.unwrap().ended, None);
        let done = json!({"status": "completed", "summary": "要約"});
        fake.message("a", 5, "compaction", 3200, &done);
        assert_eq!(only(&mut reader, &fake, 3300).context_tokens, None);
    }

    #[test]
    fn how_a_turn_ended_is_read_from_the_outcome() {
        let end = |outcome: &str, kind: &str| {
            let fake = Fake::new();
            fake.session("a", None, 1000, Some(2000));
            fake.set("a", "idle_outcome", outcome);
            fake.message("a", 1, "idle", 2000, &json!({"error": {"type": kind}}));
            let facts = only(&mut OpenCodeReader::default(), &fake, 3000);
            facts.turn.unwrap().ended.unwrap().1
        };
        let limited = |kind| TurnEnd::Limited {
            kind,
            resets_at: None,
        };
        assert_eq!(end("interrupted", ""), TurnEnd::Interrupted);
        assert_eq!(end("failed", "provider.invalid-request"), TurnEnd::Failed);
        assert_eq!(
            end("failed", "provider.rate-limit"),
            limited(LimitKind::Rate)
        );
        assert_eq!(
            end("failed", "provider.go-limit"),
            limited(LimitKind::Usage)
        );
        assert_eq!(end("failed", "provider.quota"), limited(LimitKind::Usage));
    }

    #[test]
    fn a_question_is_shown_only_once_it_is_asked() {
        let fake = Fake::new();
        fake.session("a", None, 1000, None);
        fake.message("a", 1, "assistant", 1000, &assistant(1000, None, 0));
        let input = json!({"questions": [{"question": "どちら？"}]});
        let question = |status: &str| {
            fake.part("a", 1, 0, 1100, &tool("question", status, &input, 1100));
            let facts = only(&mut OpenCodeReader::default(), &fake, 2000);
            facts.pending.first().and_then(|tool| tool.question.clone())
        };
        assert_eq!(question("streaming"), None);
        assert_eq!(question("running").as_deref(), Some("どちら？"));
        assert_eq!(question("completed"), None);
    }

    #[test]
    fn a_working_subagent_belongs_to_its_parent() {
        let fake = Fake::new();
        let mut reader = OpenCodeReader::default();
        fake.session("a", None, 1000, Some(2000));
        fake.session("b", Some("a"), 1500, None);
        fake.message("b", 1, "assistant", 2500, &assistant(2500, None, 0));
        let run = json!({"command": "ls"});
        fake.part("b", 1, 0, 2600, &tool("shell", "running", &run, 2600));
        let facts = only(&mut reader, &fake, 3000);
        assert_eq!(facts.background_agents, [("b".to_owned(), 1500)].into());
        assert_eq!(facts.pending.len(), 1);
        assert_eq!(facts.last_io, 2600);

        // 終わってから、親が結果を受け取るまで。
        fake.session("b", Some("a"), 1500, Some(4000));
        assert_eq!(only(&mut reader, &fake, 4100).background_agents.len(), 1);
        assert!(
            only(&mut reader, &fake, 4000 + LAG)
                .background_agents
                .is_empty()
        );
        fake.session("a", None, 4010, Some(4020));
        assert!(only(&mut reader, &fake, 4100).background_agents.is_empty());
    }

    #[test]
    fn old_and_archived_conversations_are_left_out() {
        let fake = Fake::new();
        let mut reader = OpenCodeReader::default();
        let mut ids = |fake: &Fake, since| {
            let found = reader.refresh(&fake.database(), since, 9000).into_iter();
            let mut ids: Vec<_> = found.map(|(_, facts)| facts.session_id).collect();
            ids.sort();
            ids
        };
        assert!(ids(&fake, 0).is_empty());
        fake.session("old", None, 1000, Some(2000));
        fake.session("new", None, 5000, Some(6000));
        fake.session("lost", None, 1500, None);
        fake.session("archived", None, 5000, Some(6000));
        fake.set("archived", "time_archived", 7000);
        assert_eq!(ids(&fake, 4000), ["new"]);
        // 一覧に出す期間を延ばした。
        assert_eq!(ids(&fake, 0), ["lost", "new", "old"]);
    }

    #[test]
    fn another_layout_or_no_database_is_not_an_error_for_others() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path());
        let mut reader = OpenCodeReader::default();
        assert!(reader.refresh(&path, 0, 0).is_empty());
        assert_eq!(count(&path).unwrap(), 0);
        assert!(!path.exists());

        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE session (id TEXT)")
            .unwrap();
        assert!(reader.refresh(&path, 0, 0).is_empty());
        assert!(count(&path).is_err());
    }
}
