//! セッションごとの、エージェントが作ったファイルとフォルダの一覧。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use shoherd_adapters::{Made, MadeReader};
use shoherd_core::{DiskFolder, DiskPart, Millis, Session};

use crate::context::mark_of;
use crate::disk::{inside, is_text_file, level, parts};
use crate::open::OpenWith;
use crate::service::{Error, Service, lock};

/// 読みかけの会話ログを覚えておく数。
const MAX_READINGS: usize = 6;
/// 会話ログが変わらなくても、裏で動くコマンドや利用者がファイルを変える。これだけたてば調べ直す。
const LOOK: Millis = 30_000;

/// 画面に出す内容。名前は絶対パスで、フォルダは `/` で終わる
#[derive(Debug, PartialEq, Serialize)]
pub struct MadeView {
    /// 読んだ記録の印
    pub mark: String,
    #[serde(flatten)]
    pub list: DiskFolder,
    /// 省略したものも含む合計
    pub bytes: u64,
}

/// 読みかけの会話ログと、前に見つけたもの。最後に使ったものが後ろ。
#[derive(Default)]
pub struct MadeReadings(Mutex<Vec<Reading>>);

struct Reading {
    id: String,
    log: MadeReader,
    made: Vec<Made>,
}

impl Service {
    /// 画面に出す内容。`seen` に前に読んだときの印を渡すと、変わっていなければ `None` を返す。
    pub fn session_files(&self, id: &str, seen: Option<&str>) -> Result<Option<MadeView>, Error> {
        let session = self.session(id)?;
        let log = self.log_of(&session)?;
        let now = (self.ports.now)();
        // 読む間に増えた分を次に読めるように、印は先に取る。規則は specs/Follow.tla
        let files = MadeReader::new(session.harness, log.clone()).files();
        let mark = format!("{} {}", mark_of(&files), now / LOOK);
        if seen == Some(mark.as_str()) {
            return Ok(None);
        }
        let made = self.find_made(&session, log, now)?;
        let bytes = made.iter().map(|one| one.size.allocated).sum();
        let list = made.iter().map(|one| DiskPart {
            name: one.path.display().to_string() + if one.is_folder { "/" } else { "" },
            title: None,
            bytes: one.size.allocated,
            modified_at: (one.size.files > 0).then_some(one.size.modified_at),
            editable: false,
        });
        let (mut parts, count) = parts(list.collect());
        for part in &mut parts {
            part.editable = is_text_file(Path::new(&part.name));
        }
        let list = DiskFolder { parts, count };
        Ok(Some(MadeView { mark, list, bytes }))
    }

    /// 一覧のフォルダか、その中のフォルダの、1段分。
    pub fn session_folder(&self, id: &str, path: &Path) -> Result<DiskFolder, Error> {
        level(&self.made_at(id, path)?)
    }

    /// 一覧にあるものか、その中のものを開く。
    pub fn open_session_file(&self, id: &str, path: &Path, with: OpenWith) -> Result<(), Error> {
        self.open_path(&self.made_at(id, path)?, with)
    }

    /// 画面から受け取った場所を、見つけたものの中だけに限る。
    fn made_at(&self, id: &str, path: &Path) -> Result<PathBuf, Error> {
        let known = {
            let readings = lock(&self.made.0);
            let reading = readings.iter().find(|reading| reading.id == id);
            reading.map(|reading| reading.made.clone())
        };
        let made = match known {
            Some(made) => made,
            None => {
                let session = self.session(id)?;
                self.find_made(&session, self.log_of(&session)?, (self.ports.now)())?
            }
        };
        let found = made.iter().find_map(|one| {
            let rest = path.strip_prefix(&one.path).ok()?;
            match rest.to_str()? {
                "" => Some(one.path.clone()),
                rest => inside(&one.path, rest),
            }
        });
        found.ok_or(Error::NotFound)
    }

    fn find_made(&self, session: &Session, log: PathBuf, now: Millis) -> Result<Vec<Made>, Error> {
        let mut readings = lock(&self.made.0);
        let known = readings.iter().position(|one| one.id == session.id);
        let known = known.map(|index| readings.remove(index));
        let mut reading = known
            .filter(|one| one.log.log() == log)
            .unwrap_or_else(|| Reading {
                id: session.id.clone(),
                log: MadeReader::new(session.harness, log),
                made: Vec::new(),
            });
        let home = self.ports.home.clone().unwrap_or_default();
        reading.made = reading.log.read(session.cwd.as_deref(), &home, now)?;
        let made = reading.made.clone();
        readings.push(reading);
        if readings.len() > MAX_READINGS {
            readings.remove(0);
        }
        Ok(made)
    }
}
