//! 会話ログを増えた分だけ読み、`LogFacts` を最新に保つ。

use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use shoherd_core::{Harness, LogFacts, Millis, Turn};

use crate::agy::AgyParser;
use crate::claude::ClaudeParser;
use crate::codex::{CodexParser, thread_name};
use crate::discover::to_millis;
use crate::disk::open_log;
use crate::grok::GrokParser;
use crate::lines::{each_line, next_line_start, read_lines};

/// 先頭から読む量。作業ディレクトリと最初の指示が入る。
const HEAD: u64 = 256 * 1024;
/// 末尾から読む量。処理の開始が見つかるまで、4倍ずつ広げて読み直す。
const TAIL: u64 = 4 * 1024 * 1024;

pub(crate) trait Parser: Send {
    fn push(&mut self, line: &[u8]);
    fn facts(&self) -> &LogFacts;
    fn facts_mut(&mut self) -> &mut LogFacts;
    /// 最後の処理の始まりを読んだか。
    fn has_start(&self) -> bool {
        self.facts().first_prompt.is_some()
    }
    /// 新しい行を読んだ後に、行からは分からないことを補う。
    fn finish(&mut self, _: &Path, _: Millis) {}
}

impl Parser for Box<dyn Parser> {
    fn push(&mut self, line: &[u8]) {
        (**self).push(line);
    }

    fn facts(&self) -> &LogFacts {
        (**self).facts()
    }

    fn facts_mut(&mut self) -> &mut LogFacts {
        (**self).facts_mut()
    }

    fn has_start(&self) -> bool {
        (**self).has_start()
    }

    fn finish(&mut self, path: &Path, modified_at: Millis) {
        (**self).finish(path, modified_at);
    }
}

fn parser(harness: Harness) -> fn() -> Box<dyn Parser> {
    match harness {
        Harness::ClaudeCode => || Box::<ClaudeParser>::default(),
        Harness::Codex => || Box::<CodexParser>::default(),
        Harness::Agy => || Box::<AgyParser>::default(),
        Harness::Grok => || Box::<GrokParser>::default(),
        // 1つの DB にまとまっているので、`OpenCodeReader` が読む。
        Harness::OpenCode => || Box::<Known>::default(),
    }
}

/// ほかで読んで、分かっていること。
#[derive(Default)]
struct Known(LogFacts);

impl Parser for Known {
    fn push(&mut self, _: &[u8]) {}

    fn facts(&self) -> &LogFacts {
        &self.0
    }

    fn facts_mut(&mut self) -> &mut LogFacts {
        &mut self.0
    }
}

/// 1つの会話ログの読み取り位置と、そこまでに分かったこと。
pub struct LogTail {
    harness: Harness,
    tail: Tail<Box<dyn Parser>>,
}

impl LogTail {
    pub fn new(harness: Harness, path: PathBuf) -> Self {
        Self {
            harness,
            tail: Tail::new(parser(harness), path),
        }
    }

    pub fn harness(&self) -> Harness {
        self.harness
    }

    pub fn facts(&self) -> &LogFacts {
        self.tail.parser.facts()
    }

    pub fn update(&mut self) -> io::Result<()> {
        self.tail.update()
    }

    /// ファイルから読む代わりに、分かっていることを渡す。
    pub fn replace(&mut self, facts: LogFacts) {
        *self.tail.parser.facts_mut() = facts;
    }
}

/// 会話ログを1度だけ読んで、分かったこと。
///
/// 圧縮した記録は先頭だけを読むので、分かるのは題名と始まりだけ。
pub fn read_facts(harness: Harness, path: &Path) -> io::Result<LogFacts> {
    if path.extension().is_some_and(|kind| kind == "zst") {
        let mut parser = parser(harness)();
        each_line(open_log(path)?.take(HEAD), |line| parser.push(line))?;
        return Ok(parser.facts().clone());
    }
    let mut tail = LogTail::new(harness, path.to_owned());
    tail.update()?;
    Ok(tail.facts().clone())
}

/// 行が増えていくファイルの読み取り位置と、そこまでを読んだ `P`
pub(crate) struct Tail<P> {
    path: PathBuf,
    empty: fn() -> P,
    pub parser: P,
    file_id: Option<u64>,
    offset: u64,
    read_once: bool,
}

impl<P: Parser> Tail<P> {
    pub fn new(empty: fn() -> P, path: PathBuf) -> Self {
        Self {
            path,
            empty,
            parser: empty(),
            file_id: None,
            offset: 0,
            read_once: false,
        }
    }

    /// 前回の続きを読む。小さくなったか別のファイルになっていれば、最初から読み直す。
    pub fn update(&mut self) -> io::Result<()> {
        let file = File::open(&self.path)?;
        let metadata = file.metadata()?;
        let (len, id) = (metadata.len(), file_id(&metadata));

        if !self.read_once || len < self.offset || id != self.file_id {
            self.first_read(&file, len)?;
            self.file_id = id;
            self.read_once = true;
        } else if len > self.offset {
            let parser = &mut self.parser;
            self.offset = read_lines(&file, self.offset, len, |line| parser.push(line))?;
        } else {
            return Ok(());
        }
        self.parser
            .finish(&self.path, to_millis(metadata.modified())?);
        Ok(())
    }

    fn first_read(&mut self, file: &File, len: u64) -> io::Result<()> {
        if len <= HEAD + TAIL {
            self.parser = (self.empty)();
            let parser = &mut self.parser;
            self.offset = read_lines(file, 0, len, |line| parser.push(line))?;
            return Ok(());
        }

        let mut head = (self.empty)();
        read_lines(file, 0, HEAD, |line| head.push(line))?;

        // 長い処理は、開始がはるか前にある。途中までで諦めると、経過時間が分からない。
        let mut size = TAIL;
        loop {
            let start = next_line_start(file, len.saturating_sub(size), len)?;
            self.parser = (self.empty)();
            let parser = &mut self.parser;
            self.offset = read_lines(file, start, len, |line| parser.push(line))?;
            if start == 0 || self.parser.has_start() {
                break;
            }
            size = size.saturating_mul(4);
        }
        merge_head(self.parser.facts_mut(), head.facts());
        Ok(())
    }
}

/// 末尾だけでは分からないことを、先頭から補う。
fn merge_head(facts: &mut LogFacts, head: &LogFacts) {
    if !head.session_id.is_empty() {
        facts.session_id.clone_from(&head.session_id);
    }
    facts.is_subagent |= head.is_subagent;
    facts.cwd = head.cwd.clone().or(facts.cwd.take());
    facts.created_at = head.created_at.or(facts.created_at);
    facts.launcher = head.launcher.clone().or(facts.launcher.take());
    facts.first_prompt = head.first_prompt.clone().or(facts.first_prompt.take());
    facts.title = facts.title.take().or_else(|| head.title.clone());
}

#[cfg(unix)]
fn file_id(metadata: &Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(metadata.ino())
}

#[cfg(not(unix))]
fn file_id(_: &Metadata) -> Option<u64> {
    None
}

pub(crate) fn parse_time(text: &str) -> Option<Millis> {
    let time: jiff::Timestamp = text.parse().ok()?;
    Some(time.as_millisecond())
}

/// 新しい処理を始め、前の処理だけに関わる情報を消す。
pub(crate) fn start_turn(facts: &mut LogFacts, at: Option<Millis>) {
    facts.turn = Some(Turn {
        started_at: at,
        ended: None,
    });
    facts.pending.clear();
    facts.edited_files.clear();
    facts.last_tool = None;
    facts.last_text = None;
    facts.compacting = false;
}

pub(crate) fn relative_to(path: &str, base: Option<&Path>) -> String {
    base.and_then(|base| Path::new(path).strip_prefix(base).ok())
        .filter(|relative| !relative.as_os_str().is_empty())
        .map_or_else(
            || path.to_owned(),
            |relative| relative.display().to_string(),
        )
}

/// Codex のスレッド名。同じ ID が複数あれば、後に書かれたものを使う。
pub fn codex_thread_names(codex_home: &Path) -> io::Result<HashMap<String, String>> {
    let file = match File::open(codex_home.join("session_index.jsonl")) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => return Err(error),
    };
    let len = file.metadata()?.len();
    let mut names = HashMap::new();
    read_lines(&file, 0, len, |line| names.extend(thread_name(line)))?;
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    fn user(second: u32, text: &str) -> String {
        format!(
            "{{\"type\":\"user\",\"sessionId\":\"s1\",\"cwd\":\"/w\",\"timestamp\":\"2026-12-24T01:00:{second:02}Z\",\"message\":{{\"content\":\"{text}\"}}}}\n"
        )
    }

    fn reply(second: u32, id: &str, stop: &str, text: &str) -> String {
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"2026-12-24T01:00:{second:02}Z\",\"message\":{{\"id\":\"{id}\",\"stop_reason\":\"{stop}\",\"content\":[{{\"type\":\"text\",\"text\":\"{text}\"}}]}}}}\n"
        )
    }

    fn append(path: &Path, text: &str) {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    fn tail(path: &Path) -> LogTail {
        let mut tail = LogTail::new(Harness::ClaudeCode, path.to_owned());
        tail.update().unwrap();
        tail
    }

    #[test]
    fn appended_lines_are_read_once_even_when_split() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s1.jsonl");
        append(&path, &user(0, "one"));
        let mut tail = tail(&path);
        assert_eq!(tail.facts().first_prompt.as_deref(), Some("one"));

        let line = reply(5, "m1", "end_turn", "done");
        let (first, second) = line.split_at(40);
        append(&path, first);
        tail.update().unwrap();
        assert!(tail.facts().turn.as_ref().unwrap().ended.is_none());
        append(&path, second);
        tail.update().unwrap();
        assert!(tail.facts().turn.as_ref().unwrap().ended.is_some());
    }

    #[test]
    fn truncated_or_replaced_files_are_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s1.jsonl");
        append(&path, &user(0, "a long first prompt"));
        let mut tail = tail(&path);

        fs::write(&path, user(0, "new")).unwrap();
        tail.update().unwrap();
        assert_eq!(tail.facts().first_prompt.as_deref(), Some("new"));

        let other = dir.path().join("other");
        fs::write(&other, user(0, "replaced and longer")).unwrap();
        fs::rename(&other, &path).unwrap();
        tail.update().unwrap();
        assert_eq!(
            tail.facts().first_prompt.as_deref(),
            Some("replaced and longer")
        );
    }

    #[test]
    fn large_logs_use_the_head_and_the_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s1.jsonl");
        let filler = reply(1, "m", "tool_use", &"x".repeat(100_000));
        append(&path, &user(0, "first"));
        for _ in 0..60 {
            append(&path, &filler);
        }
        append(&path, &user(30, "second"));
        append(&path, &reply(31, "m2", "end_turn", "done"));

        let tail = tail(&path);
        let facts = tail.facts();
        assert_eq!(facts.first_prompt.as_deref(), Some("first"));
        let turn = facts.turn.as_ref().unwrap();
        assert_eq!(turn.started_at, parse_time("2026-12-24T01:00:30Z"));
    }

    #[test]
    fn the_start_is_found_however_long_the_turn_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s1.jsonl");
        append(&path, &user(0, "first"));
        let filler = reply(1, "m", "tool_use", &"x".repeat(1_000_000));
        for _ in 0..18 {
            append(&path, &filler);
        }
        let tail = tail(&path);
        let turn = tail.facts().turn.as_ref().unwrap();
        assert_eq!(turn.started_at, parse_time("2026-12-24T01:00:00Z"));
        assert_eq!(turn.ended, None);
    }

    #[test]
    fn latest_thread_name_is_used() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("session_index.jsonl"),
            "{\"id\":\"a\",\"thread_name\":\"old\"}\nbroken\n{\"id\":\"a\",\"thread_name\":\"new\"}\n",
        )
        .unwrap();
        assert_eq!(codex_thread_names(dir.path()).unwrap()["a"], "new");
        assert!(
            codex_thread_names(&dir.path().join("none"))
                .unwrap()
                .is_empty()
        );
    }
}
