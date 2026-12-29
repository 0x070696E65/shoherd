//! 会話ログから、外とのやりとりになりうるものを取り出す。
//!
//! 一度読んだところは読まない。どの通信のものかを決めるのは `shoherd-core`

mod agy;
mod claude;
mod codex;
mod contents;
mod grok;
mod opencode;

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use shoherd_core::{Action, Call, Harness, Millis, ModelCall};

use self::contents::Notes;
pub use self::contents::read_contents;
pub(crate) use self::opencode::output as opencode_output;
use crate::context::context_files;
use crate::discover::entries;
use crate::lines::{next_line_start, read_lines};
use crate::log::parse_time;
use crate::made::Writes;

/// 覚えておくコマンドの長さ。ファイルの中身を丸ごと渡すコマンドがある
const MAX_COMMAND: usize = 4000;

/// 1つの会話のやりとり。サブエージェントのものも含む。
pub struct CallReader {
    harness: Harness,
    log: PathBuf,
    files: HashMap<PathBuf, Follower>,
    /// ファイルを書くツールが扱ったものも集める
    with_writes: bool,
}

impl CallReader {
    pub fn new(harness: Harness, log: PathBuf) -> Self {
        Self {
            harness,
            log,
            files: HashMap::new(),
            with_writes: false,
        }
    }

    pub(crate) fn with_writes(harness: Harness, log: PathBuf) -> Self {
        Self {
            with_writes: true,
            ..Self::new(harness, log)
        }
    }

    /// 読んだところまでの、ファイルを書くツールが扱ったもの。
    pub(crate) fn writes(&mut self) -> io::Result<Writes> {
        if self.harness == Harness::OpenCode {
            return opencode::writes(&self.log);
        }
        let mut writes = Writes::default();
        for follower in self.files.values_mut() {
            writes.extend(follower.parser.book().writes.as_ref());
        }
        Ok(writes)
    }

    pub fn log(&self) -> &Path {
        &self.log
    }

    /// `since` より後のやりとり。終わっていないものも含む。
    pub fn read(&mut self, since: Millis) -> io::Result<Vec<Call>> {
        if self.harness == Harness::OpenCode {
            return opencode::calls(&self.log, since);
        }
        let logs = self.logs();
        self.files.retain(|path, _| logs.contains(path));
        let mut calls = Vec::new();
        for path in logs {
            let (harness, with_writes) = (self.harness, self.with_writes);
            let follower = self.files.entry(path.clone()).or_insert_with(|| {
                let mut parser = parser(harness);
                parser.book().writes = with_writes.then(Writes::default);
                Follower::new(parser)
            });
            follower.update(&path, since)?;
            follower.parser.collect(&mut calls);
        }
        if self.harness == Harness::Agy {
            agy::finish(&self.log, &mut calls)?;
        }
        calls.retain(|call| call.started_at >= since);
        Ok(calls)
    }

    /// 読むファイル。どれかが変われば、やりとりも変わる。
    pub fn files(&self) -> Vec<PathBuf> {
        if self.harness == Harness::OpenCode {
            return context_files(self.harness, &self.log);
        }
        let mut files = self.logs();
        if self.harness == Harness::Agy {
            files.extend(agy::files(&self.log));
        }
        files
    }

    fn logs(&self) -> Vec<PathBuf> {
        let mut logs = vec![self.log.clone()];
        match self.harness {
            // サブエージェントも、同じプロセスが動かす。
            Harness::ClaudeCode => {
                let folder = self.log.with_extension("").join("subagents");
                let is_log = |path: &PathBuf| path.extension().is_some_and(|name| name == "jsonl");
                logs.extend(entries(&folder, false).map(|(path, _)| path).filter(is_log));
            }
            Harness::Grok => logs.push(self.log.with_file_name(crate::grok::UPDATES)),
            Harness::Codex | Harness::Agy | Harness::OpenCode => {}
        }
        logs
    }
}

trait CallParser: Send {
    fn push(&mut self, line: &[u8]);
    fn collect(&self, calls: &mut Vec<Call>);
    fn book(&mut self) -> &mut Book;
    /// 送ったことが、まだ `Book` にない依頼。
    fn waiting(&self) -> Option<String> {
        None
    }
}

fn parser(harness: Harness) -> Box<dyn CallParser> {
    match harness {
        Harness::ClaudeCode => Box::<claude::Parser>::default(),
        Harness::Codex => Box::<codex::Parser>::default(),
        Harness::Agy => Box::<agy::Parser>::default(),
        Harness::Grok => Box::<grok::Parser>::default(),
        Harness::OpenCode => Box::<Nothing>::default(),
    }
}

/// 行に分かれたファイルがないもの。
#[derive(Default)]
struct Nothing(Book);

impl CallParser for Nothing {
    fn push(&mut self, _: &[u8]) {}

    fn collect(&self, _: &mut Vec<Call>) {}

    fn book(&mut self) -> &mut Book {
        &mut self.0
    }
}

/// 1つのファイルの読み取り位置と、そこまでのやりとり。
struct Follower {
    parser: Box<dyn CallParser>,
    /// まだ読んでいなければ `None`
    next: Option<u64>,
}

impl Follower {
    fn new(parser: Box<dyn CallParser>) -> Self {
        Self { parser, next: None }
    }

    fn update(&mut self, path: &Path, since: Millis) -> io::Result<()> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let len = file.metadata()?.len();
        let start = match self.next {
            Some(next) if next <= len => next,
            _ => start_of(&file, len, since)?,
        };
        let parser = &mut self.parser;
        self.next = Some(read_lines(&file, start, len, |line| parser.push(line))?);
        Ok(())
    }
}

#[derive(Deserialize)]
struct Stamp {
    #[serde(alias = "created_at", alias = "ts")]
    timestamp: Option<Value>,
}

/// `since` より後の行が始まる位置。何百 MB もあるログの、古いところを読まずに済ませる。
fn start_of(file: &File, len: u64, since: Millis) -> io::Result<u64> {
    /// これより狭ければ、そのまま読む。
    const NEAR: u64 = 4 * 1024 * 1024;
    let (mut old, mut new) = (0, len);
    while new - old > NEAR {
        let middle = old + (new - old) / 2;
        let start = next_line_start(file, middle, new)?;
        let is_old = match first_time(file, start, new)? {
            Some(at) => at < since,
            None => false,
        };
        if is_old {
            old = start;
        } else {
            new = middle;
        }
    }
    Ok(old)
}

/// `start` より後で、最初に書かれている時刻。
fn first_time(file: &File, start: u64, end: u64) -> io::Result<Option<Millis>> {
    /// 時刻のない行は、これより長くは続かない。
    const STEP: u64 = 1024 * 1024;
    let mut found = None;
    let mut next = start;
    while found.is_none() && next < end {
        let mut size = STEP;
        let read = loop {
            let until = end.min(next + size);
            let read = read_lines(file, next, until, |line| {
                if found.is_none()
                    && let Ok(stamp) = serde_json::from_slice::<Stamp>(line)
                {
                    found = stamp.timestamp.as_ref().and_then(time_in);
                }
            })?;
            if read > next || until == end {
                break read;
            }
            size *= 2;
        };
        if read == next {
            break;
        }
        next = read;
    }
    Ok(found)
}

/// 文字か、秒で書かれた時刻。
fn time_in(value: &Value) -> Option<Millis> {
    match value {
        Value::String(text) => parse_time(text),
        value => value.as_i64().map(|seconds| seconds * 1000),
    }
}

/// 覚えているやりとり。
#[derive(Default)]
struct Book {
    calls: HashMap<String, Call>,
    /// 送受信した内容。1つのやりとりを詳しく見るときだけ集める
    notes: Option<Notes>,
    /// ファイルを書くツールが扱ったもの。作ったファイルを調べるときだけ集める
    writes: Option<Writes>,
}

impl Book {
    fn open(&mut self, id: &str, started_at: Millis, action: Action) {
        if let Some(notes) = &mut self.notes
            && matches!(action, Action::Model(_))
        {
            notes.asked(id);
        }
        let call = Call {
            id: id.to_owned(),
            started_at,
            ended_at: None,
            action,
        };
        self.calls.insert(id.to_owned(), call);
    }

    fn wrote(&mut self, id: &str, at: Millis, path: &str) {
        if let Some(writes) = &mut self.writes {
            writes.open(id, at, path);
        }
    }

    fn close(&mut self, id: &str, at: Millis) {
        if let Some(writes) = &mut self.writes {
            writes.close(id, at);
        }
        if let Some(call) = self.calls.get_mut(id) {
            call.ended_at = Some(at.max(call.started_at));
        }
    }

    fn model(&mut self, id: &str) -> Option<&mut ModelCall> {
        match &mut self.calls.get_mut(id)?.action {
            Action::Model(call) => Some(call),
            _ => None,
        }
    }

    fn set_status(&mut self, id: &str, found: u16) {
        if let Some(call) = self.calls.get_mut(id)
            && let Action::Web { status, .. } = &mut call.action
        {
            *status = Some(found);
        }
    }

    fn collect(&self, calls: &mut Vec<Call>) {
        calls.extend(self.calls.values().cloned());
    }
}

fn command(text: &str) -> Action {
    let end = text.char_indices().nth(MAX_COMMAND);
    let command = end.map_or(text, |(end, _)| &text[..end]).to_owned();
    Action::Command { command }
}

/// `mcp__サーバー__ツール` の形の名前。
fn mcp(name: &str) -> Option<Action> {
    let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
    Some(Action::Mcp {
        server: server.to_owned(),
        tool: tool.to_owned(),
    })
}

fn web(search: bool, target: &str) -> Action {
    Action::Web {
        search,
        target: target.to_owned(),
        status: None,
    }
}

/// 文の中の、失敗を表す HTTP の状態。
fn status_in(text: &str) -> Option<u16> {
    let words = text.split(|c: char| !c.is_ascii_alphanumeric());
    words
        .filter(|word| word.len() == 3)
        .filter_map(|word| word.parse().ok())
        .find(|status| (400..600).contains(status))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write as _;

    /// 始まった順の、`(始まり, 終わり, やりとり)`
    pub fn shown(mut calls: Vec<Call>) -> Vec<(Millis, Option<Millis>, Action)> {
        calls.sort_by_key(|call| call.started_at);
        let calls = calls.into_iter();
        calls
            .map(|call| (call.started_at, call.ended_at, call.action))
            .collect()
    }

    pub fn parsed(harness: Harness, lines: &[&str]) -> Vec<(Millis, Option<Millis>, Action)> {
        let mut parser = parser(harness);
        for line in lines {
            parser.push(line.as_bytes());
        }
        let mut calls = Vec::new();
        parser.collect(&mut calls);
        shown(calls)
    }

    fn row(second: i64, size: usize) -> String {
        let at = jiff::Timestamp::from_millisecond(second * 1000).unwrap();
        let filler = "x".repeat(size);
        format!(
            "{{\"type\":\"other\",\"filler\":\"{filler}\"}}\n{{\"type\":\"api-request\",\"id\":\"q{second}\",\"timestamp\":\"{at}\",\"params\":{{\"model\":\"m\"}}}}\n"
        )
    }

    #[test]
    fn only_the_recent_part_of_a_large_log_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jsonl");
        let text: String = (0..60).map(|second| row(second, 300_000)).collect();
        fs::write(&path, text).unwrap();
        let file = File::open(&path).unwrap();
        let len = file.metadata().unwrap().len();
        let start = start_of(&file, len, 50_000).unwrap();
        assert!(start > len / 2 && start < len * 5 / 6, "{start} / {len}");
        assert_eq!(start_of(&file, len, 0).unwrap(), 0);

        let mut reader = CallReader::new(Harness::ClaudeCode, path.clone());
        let started = |calls: Vec<Call>| {
            let started = shown(calls).into_iter().map(|(at, ..)| at / 1000);
            started.collect::<Vec<_>>()
        };
        assert_eq!(started(reader.read(57_000).unwrap()), [57, 58, 59]);
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(row(60, 1).as_bytes()).unwrap();
        assert_eq!(started(reader.read(58_000).unwrap()), [58, 59, 60]);
    }

    #[test]
    fn a_status_is_read_from_the_reason() {
        assert_eq!(status_in("API Error: 529 {\"type\"}"), Some(529));
        assert_eq!(status_in("Connection lost after 200 ms"), None);
    }
}
