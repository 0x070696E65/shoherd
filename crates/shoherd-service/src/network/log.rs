//! 測った往復と、測っていた期間を、セッションごとのファイルに残す。

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use shoherd_core::{Millis, Trip};

use crate::context::write_private;

/// これより短い間は、測るのをやめていなかったものとする。アプリを入れ替えたときなど
const SHORT: Millis = 15_000;
/// 測っている期間の終わりを書き直す間隔。強制的に終わらせられても、ずれはこれより小さい
const STEP: Millis = 60_000;
const SPANS: &str = "spans.json";

/// 測っていた期間。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub from: Millis,
    pub to: Millis,
}

pub struct TrafficLog {
    folder: PathBuf,
    spans: Vec<Span>,
    /// 最後の期間が、まだ続いているか
    is_measuring: bool,
    written_at: Millis,
}

impl TrafficLog {
    pub fn open(folder: PathBuf) -> Self {
        let spans = fs::read(folder.join(SPANS)).unwrap_or_default();
        Self {
            folder,
            spans: serde_json::from_slice(&spans).unwrap_or_default(),
            is_measuring: false,
            written_at: 0,
        }
    }

    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// `from` から `to` まで測った。`is_new` は、測り直したとき
    pub fn measured(&mut self, from: Millis, to: Millis, is_new: bool) -> io::Result<()> {
        let last = self.spans.last_mut();
        let last = last.filter(|last| {
            let is_on = self.is_measuring && !is_new;
            is_on || (from >= last.from && from - last.to < SHORT)
        });
        match last {
            Some(last) => last.to = last.to.max(to),
            None => self.spans.push(Span { from, to }),
        }
        let is_first = !self.is_measuring || is_new;
        self.is_measuring = true;
        if is_first || to - self.written_at >= STEP {
            self.written_at = to;
            self.write_spans()?;
        }
        Ok(())
    }

    pub fn stopped(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.is_measuring) {
            self.write_spans()?;
        }
        Ok(())
    }

    fn write_spans(&self) -> io::Result<()> {
        replace(
            &self.folder.join(SPANS),
            &serde_json::to_string(&self.spans)?,
        )
    }

    fn file(&self, id: &str) -> PathBuf {
        let is_safe = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
        let name = id.chars().map(|c| if is_safe(c) { c } else { '-' });
        let name: String = name.take(120).collect();
        self.folder.join(format!("{name}.jsonl"))
    }

    pub fn add(&self, trip: &Trip) -> io::Result<()> {
        let mut line = serde_json::to_string(trip)?;
        line.push('\n');
        for id in &trip.owners {
            let path = self.file(id);
            if !path.exists() {
                write_private(&path, "")?;
            }
            let mut options = OpenOptions::new();
            let mut file = options.append(true).mode(0o600).open(path)?;
            file.write_all(line.as_bytes())?;
        }
        Ok(())
    }

    pub fn read(&self, id: &str) -> Vec<Trip> {
        read(&self.file(id))
    }

    /// ファイルの大きさ。増えたかどうかを見分ける
    pub fn size(&self, id: &str) -> u64 {
        fs::metadata(self.file(id)).map_or(0, |file| file.len())
    }

    /// `since` より前のものを消す。
    pub fn forget(&mut self, since: Millis) -> io::Result<()> {
        self.spans.retain(|span| span.to >= since);
        let files = match fs::read_dir(&self.folder) {
            Ok(files) => files,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for path in files.flatten().map(|file| file.path()) {
            if path.extension().is_none_or(|kind| kind != "jsonl") {
                continue;
            }
            let mut trips = read(&path);
            let count = trips.len();
            trips.retain(|trip| trip.ended_at >= since);
            if trips.is_empty() {
                fs::remove_file(&path)?;
            } else if trips.len() < count {
                let lines = trips.iter().map(|trip| {
                    let line = serde_json::to_string(trip)?;
                    Ok(line + "\n")
                });
                let text = lines.collect::<serde_json::Result<String>>()?;
                replace(&path, &text)?;
            }
        }
        Ok(())
    }
}

/// 途中で止まっても、元のファイルが残るように書き換える。
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let next = path.with_extension("tmp");
    write_private(&next, text)?;
    fs::rename(next, path)
}

/// 書いている途中で止まった行は、読まずに飛ばす。
fn read(path: &Path) -> Vec<Trip> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines = text.lines();
    lines
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trip(ended_at: Millis, owners: &[&str]) -> Trip {
        Trip {
            ended_at,
            owners: owners.iter().map(|id| (*id).to_owned()).collect(),
            ..Trip::default()
        }
    }

    #[test]
    fn old_trips_are_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("network");
        let mut log = TrafficLog::open(folder.clone());
        log.forget(0).unwrap();
        log.add(&trip(10, &["claude-code:a"])).unwrap();
        log.add(&trip(90, &["claude-code:a", "claude-code:b"]))
            .unwrap();
        let ends = |log: &TrafficLog, id: &str| {
            let trips = log.read(id).into_iter();
            trips.map(|trip| trip.ended_at).collect::<Vec<_>>()
        };
        assert_eq!(ends(&log, "claude-code:a"), [10, 90]);
        assert!(log.size("claude-code:b") > 0);
        log.forget(50).unwrap();
        assert_eq!(ends(&log, "claude-code:a"), [90]);
        log.forget(100).unwrap();
        assert!(fs::read_dir(folder).unwrap().next().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = TrafficLog::open(dir.path().join("network"));
        log.add(&trip(10, &["a"])).unwrap();
        let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(log.file("a")), 0o600);
        assert_eq!(mode(dir.path().join("network")), 0o700);
    }

    #[test]
    fn a_short_break_is_not_a_gap() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("network");
        let spans = |log: &TrafficLog| {
            let spans = log.spans().iter().map(|span| (span.from, span.to));
            spans.collect::<Vec<_>>()
        };
        let mut log = TrafficLog::open(folder.clone());
        log.measured(1000, 2000, true).unwrap();
        log.measured(2000, 50_000, false).unwrap();
        log.stopped().unwrap();
        let mut log = TrafficLog::open(folder);
        log.measured(55_000, 60_000, true).unwrap();
        assert_eq!(spans(&log), [(1000, 60_000)]);
        log.measured(90_000, 91_000, true).unwrap();
        assert_eq!(spans(&log), [(1000, 60_000), (90_000, 91_000)]);
        log.forget(80_000).unwrap();
        assert_eq!(spans(&log), [(90_000, 91_000)]);
    }
}
