//! 今エージェントに送られている内容を、画面とテキストエディタで見せる。

use std::fmt::Write as _;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use shoherd_adapters::{context_files, read_context};
use shoherd_core::{Context, ContextEntry, ContextPart, Millis, PartKind, Session};

use crate::handout;
use crate::open::Destination;
use crate::service::{Error, Service};

/// エディタで開くファイルを置くフォルダ。
const FOLDER: &str = "contexts";

/// 画面に出す内容。
#[derive(Debug, PartialEq, Serialize)]
pub struct Reading {
    /// 読んだ記録の印
    pub mark: String,
    pub context: Context,
}

/// 全文と、項目ごとの場所。
#[derive(Debug, Default, PartialEq)]
pub struct Document {
    pub text: String,
    pub sections: Vec<Section>,
}

/// 項目が書かれている行。1から数え、始めの行は見出し。
#[derive(Debug, PartialEq)]
pub struct Section {
    pub kind: PartKind,
    pub first: usize,
    pub last: usize,
}

impl Document {
    fn lines(&self) -> usize {
        self.text.matches('\n').count()
    }
}

impl Service {
    /// 画面に出す内容。`seen` に前に読んだときの印を渡すと、記録が変わっていなければ `None` を返す。
    pub fn context(&self, id: &str, seen: Option<&str>) -> Result<Option<Reading>, Error> {
        let session = self.session(id)?;
        let log = self.log_of(&session)?;
        // 読む間に増えた行を次に読めるように、印は先に取る。規則は specs/Follow.tla
        let mark = mark_of(&context_files(session.harness, &log));
        if seen == Some(mark.as_str()) {
            return Ok(None);
        }
        let mut context = read_context(session.harness, &log)?;
        context.shorten();
        Ok(Some(Reading { mark, context }))
    }

    /// 全文をファイルに書き出し、既定のテキストエディタで開く。
    pub fn open_context(&self, id: &str) -> Result<(), Error> {
        let session = self.session(id)?;
        let context = read_context(session.harness, &self.log_of(&session)?)?;
        let path = self.config.join(FOLDER).join(file_name(&session));
        let document = self.document(session.title.as_deref(), &context);
        write_private(&path, &document.text)?;
        Ok(self.ports.opener.open(&Destination::Text(path))?)
    }

    /// 書き出したファイルを消す。会話の中身なので、アプリを終えた後に残さない。
    ///
    /// `shoherd mcp` が強制的に止められて残したものも、ここで消す。
    pub fn forget_contexts(&self) {
        let _ = fs::remove_dir_all(self.config.join(FOLDER));
        handout::sweep(&self.config);
    }

    pub(crate) fn log_of(&self, session: &Session) -> Result<PathBuf, Error> {
        let logs = self.lock_monitor().logs_of(&session.id);
        let changed_at = |log: &PathBuf| fs::metadata(log).and_then(|file| file.modified()).ok();
        let log = logs.into_iter().max_by_key(changed_at);
        log.ok_or(Error::NotFound)
    }

    pub(crate) fn document(&self, title: Option<&str>, context: &Context) -> Document {
        let title = title.map_or_else(
            || self.message("session.untitled"),
            |title| title.replace('\n', " "),
        );
        let mut document = Document {
            text: format!("# {title}\n\n{}", self.context_outline(context)),
            sections: Vec::new(),
        };
        for part in &context.parts {
            self.write_part(&mut document, part, "##");
        }
        document
    }

    /// 合計と、項目ごとの量。
    pub(crate) fn context_outline(&self, context: &Context) -> String {
        let mut text = self.total(context) + "\n";
        for part in &context.parts {
            let _ = writeln!(text, "- {}", self.outline(part));
            for inner in &part.parts {
                let _ = writeln!(text, "  - {}", self.outline(inner));
            }
        }
        text
    }

    /// 1つの項目だけの文書。
    pub(crate) fn part_document(&self, part: &ContextPart) -> String {
        let mut document = Document {
            text: format!("# {}\n", self.outline(part)),
            sections: Vec::new(),
        };
        for entry in &part.entries {
            self.write_entry(&mut document.text, entry, "##");
        }
        for inner in &part.parts {
            self.write_part(&mut document, inner, "##");
        }
        document.text
    }

    /// `mark` は、見出しの深さを表す `#`。
    fn write_part(&self, document: &mut Document, part: &ContextPart, mark: &str) {
        let at = document.sections.len();
        // 前の行の終わりに、空行と見出しが続く。
        let first = document.lines() + 2;
        document.sections.push(Section {
            kind: part.kind,
            first,
            last: first,
        });
        let text = &mut document.text;
        let _ = write!(text, "\n{mark} {}\n", self.name(part.kind));
        if part.count == 0 {
            let _ = write!(text, "\n{}\n", self.message("context.missing"));
        }
        let inner = format!("{mark}#");
        for entry in &part.entries {
            self.write_entry(text, entry, &inner);
        }
        for part in &part.parts {
            self.write_part(document, part, &inner);
        }
        document.sections[at].last = document.lines();
    }

    fn total(&self, context: &Context) -> String {
        let estimate = self.message("context.estimate");
        let Some(tokens) = context.tokens else {
            return format!("{estimate}\n");
        };
        let total = match context.limit {
            Some(limit) => self
                .message("context.totalOf")
                .replace("{limit}", &thousands(limit)),
            None => self.message("context.total"),
        };
        let total = total.replace("{count}", &thousands(tokens));
        format!("{total} | {estimate}\n")
    }

    /// 始めに並べる、項目の名前と量。
    fn outline(&self, part: &ContextPart) -> String {
        let name = self.name(part.kind);
        if part.count == 0 {
            return format!("{name}: {}", self.message("context.missing"));
        }
        let count = self.message("context.count");
        let count = count.replace("{count}", &part.count.to_string());
        if part.kind == PartKind::PastSummaries {
            return format!("{name}: {count}");
        }
        let about = self.message("context.about");
        let about = about.replace("{count}", &thousands(part.tokens));
        format!("{name}: {about} ({count})")
    }

    fn name(&self, kind: PartKind) -> String {
        self.message(&format!("context.part.{}", kind.key()))
    }

    fn write_entry(&self, text: &mut String, entry: &ContextEntry, mark: &str) {
        let author =
            (entry.author).map(|one| self.message(&format!("context.author.{}", one.key())));
        let title = entry.title.as_ref().map(|title| title.replace('\n', " "));
        let names = author.into_iter().chain(title);
        let heading: Vec<_> = names.chain(entry.at.and_then(time)).collect();
        if !heading.is_empty() {
            let _ = write!(text, "\n{mark} {}\n", heading.join(" | "));
        }
        let _ = match &entry.text {
            Some(body) => {
                let fence = fence(body);
                write!(text, "\n{fence}text\n{body}\n{fence}\n")
            }
            None => write!(text, "\n{}\n", self.message("context.sealed")),
        };
    }
}

/// 同じセッションを何度開いても、ファイルは増やさない。
fn file_name(session: &Session) -> String {
    let (project, id) = (&session.project, &session.session_id);
    format!("{}-{}.md", safe_name(project), safe_name(id))
}

/// ファイル名に使える文字だけにする。
pub(crate) fn safe_name(text: &str) -> String {
    let is_safe = |c: char| c.is_alphanumeric() || "-_".contains(c);
    let safe = text.chars().map(|c| if is_safe(c) { c } else { '-' });
    safe.take(60).collect()
}

/// すべてのファイルの、更新時刻と大きさ。どれかが書き換わると変わる。
pub(crate) fn mark_of(files: &[PathBuf]) -> String {
    let marks = files.iter().map(|path| {
        let Ok(file) = fs::metadata(path) else {
            return String::new();
        };
        let changed_at = file.modified().unwrap_or(UNIX_EPOCH);
        let changed_at = changed_at.duration_since(UNIX_EPOCH).unwrap_or_default();
        format!("{}-{}", changed_at.as_nanos(), file.len())
    });
    marks.collect::<Vec<_>>().join(" ")
}

pub(crate) fn write_private(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        private_folder(folder)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    options.open(path)?.write_all(text.as_bytes())
}

/// 本人だけが開けるフォルダ。
pub(crate) fn private_folder(path: &Path) -> io::Result<()> {
    let mut folder = DirBuilder::new();
    folder.recursive(true).mode(0o700).create(path)
}

/// 画面と同じ「5.2k」の形にする。
fn thousands(tokens: u64) -> String {
    let count = (tokens as f64 / 1000.0).max(0.1);
    if count < 9.95 {
        format!("{count:.1}k")
    } else {
        format!("{count:.0}k")
    }
}

fn time(at: Millis) -> Option<String> {
    let at = jiff::Timestamp::from_millisecond(at).ok()?;
    let at = at.to_zoned_datetime(jiff::tz::TimeZone::system());
    Some(at.strftime("%Y-%m-%d %H:%M:%S").to_string())
}

/// 中の文にある囲みより長い囲み。
fn fence(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max();
    "`".repeat(longest.unwrap_or_default().max(2) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_never_closes_its_own_fence() {
        assert_eq!(fence("なし"), "```");
        assert_eq!(fence("a\n````md\n````"), "`````");
    }

    #[test]
    fn tokens_are_rounded_the_same_way_as_on_the_screen() {
        let shown = [10, 5240, 9960, 134_200].map(thousands);
        assert_eq!(shown, ["0.1k", "5.2k", "10k", "134k"]);
    }
}
