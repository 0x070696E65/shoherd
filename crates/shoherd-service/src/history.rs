//! 保存されている会話の一覧と、その中身。`shoherd` コマンドと MCP が使う。
//!
//! 画面の会話履歴はフォルダごとの容量を見せる。こちらは、読む会話を選べるように、新しい順に題名を並べる。

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;

use serde::Serialize;
use shoherd_adapters::{
    Conversation, ConversationGroup, codex_thread_names, read_context, read_remarks,
};
use shoherd_core::{Context, Harness, Millis, Remark, first_line, mask};

use crate::row::shorten;
use crate::service::{Error, Service, lock};

/// 読めるメモリの大きさ。エージェントが書く覚え書きは、ふつう数 KB しかない。
const MAX_MEMORY: u64 = 4 << 20;

/// 会話の絞り込み。
#[derive(Debug, Clone, Default)]
pub struct HistoryFilter {
    pub harness: Option<Harness>,
    /// 作業フォルダのパスに含まれる文字
    pub project: Option<String>,
    /// これより後に書かれたもの
    pub since: Option<Millis>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRow {
    /// セッションの一覧と同じ形の ID
    pub id: String,
    pub harness: Harness,
    pub title: Option<String>,
    pub cwd: Option<PathBuf>,
    /// プロジェクトを選ばずに始めた会話か
    pub has_no_project: bool,
    pub bytes: u64,
    pub modified_at: Millis,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct History {
    /// 新しい順
    pub conversations: Vec<HistoryRow>,
    /// 省略する前の件数
    pub count: usize,
}

/// 1度に見つけた、すべての会話。探すのに時間がかかるので、持っておいて使い回す。
pub struct Archive(Vec<Found>);

struct Found {
    id: String,
    cwd: Option<PathBuf>,
    has_no_project: bool,
    conversation: Conversation,
}

impl Archive {
    /// 新しい順
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|one| one.id.as_str())
    }

    fn one(&self, id: &str) -> Result<&Found, Error> {
        let mut found = self.0.iter();
        found.find(|one| one.id == id).ok_or(Error::NotFound)
    }

    fn log(&self, id: &str) -> Result<(Harness, PathBuf), Error> {
        let conversation = &self.one(id)?.conversation;
        let log = conversation.log().ok_or(Error::NotFound)?;
        Ok((conversation.harness, log))
    }

    /// 会話の始めから終わりまでの発言。
    pub fn remarks(&self, id: &str) -> Result<Vec<Remark>, Error> {
        let (harness, log) = self.log(id)?;
        Ok(read_remarks(harness, &log)?)
    }

    /// 終わりに、エージェントに送られていた内容の全文。
    pub fn context(&self, id: &str) -> Result<Context, Error> {
        let (harness, log) = self.log(id)?;
        Ok(read_context(harness, &log)?)
    }
}

impl HistoryFilter {
    fn accepts(&self, found: &Found) -> bool {
        let one = &found.conversation;
        let is_in = |project: &String| {
            let cwd = found.cwd.as_ref();
            cwd.is_some_and(|cwd| cwd.to_string_lossy().contains(project.as_str()))
        };
        self.harness.is_none_or(|harness| harness == one.harness)
            && self.project.as_ref().is_none_or(is_in)
            && self.since.is_none_or(|since| one.size.modified_at >= since)
    }
}

impl Service {
    /// すべての会話を探す。別のアカウントに写しがあれば、新しいほうだけにする。
    pub(crate) fn archive(&self) -> Archive {
        let groups = lock(&self.disk.scanner).conversations(&self.homes());
        let split = |group: ConversationGroup| {
            let (cwd, has_no_project) = (group.cwd, group.has_no_project);
            let conversations = group.conversations.into_iter();
            conversations.map(move |conversation| Found {
                id: format!("{}:{}", conversation.harness.key(), conversation.session_id),
                cwd: cwd.clone(),
                has_no_project,
                conversation,
            })
        };
        let mut found: Vec<_> = groups.into_iter().flat_map(split).collect();
        found
            .sort_by_cached_key(|one| (Reverse(one.conversation.size.modified_at), one.id.clone()));
        let mut seen = HashSet::new();
        found.retain(|one| seen.insert(one.id.clone()));
        Archive(found)
    }

    pub(crate) fn history(&self, archive: &Archive, filter: &HistoryFilter) -> History {
        let found = archive.0.iter().filter(|one| filter.accepts(one));
        let found: Vec<_> = found.collect();
        let names = self.codex_names();
        let listed = found.iter().take(filter.limit);
        History {
            conversations: listed.map(|one| self.history_row(one, &names)).collect(),
            count: found.len(),
        }
    }

    pub(crate) fn history_one(&self, archive: &Archive, id: &str) -> Result<HistoryRow, Error> {
        Ok(self.history_row(archive.one(id)?, &self.codex_names()))
    }

    fn codex_names(&self) -> HashMap<String, String> {
        let homes = self.homes();
        let names = homes.of(Harness::Codex).map(codex_thread_names);
        names.flat_map(Result::unwrap_or_default).collect()
    }

    /// 題名は、セッションの一覧と同じ順に探す。
    fn history_row(&self, found: &Found, codex_names: &HashMap<String, String>) -> HistoryRow {
        let one = &found.conversation;
        let homes = self.homes();
        let thread = {
            let mut monitor = self.lock_monitor();
            let thread = monitor.t3_thread(&homes, &one.session_id);
            thread.and_then(|(_, thread)| thread.title.clone())
        };
        let is_codex = one.harness == Harness::Codex;
        let named = || {
            let name = codex_names.get(&one.session_id);
            name.filter(|_| is_codex).cloned()
        };
        let title = thread.or_else(named).or_else(|| one.heading());
        HistoryRow {
            id: found.id.clone(),
            harness: one.harness,
            title: title
                .as_deref()
                .and_then(first_line)
                .map(|title| shorten(&mask(title))),
            cwd: found.cwd.clone(),
            has_no_project: found.has_no_project,
            bytes: one.size.bytes,
            modified_at: one.size.modified_at,
        }
    }

    /// メモリのファイルの中身。`entry_id` は、先に調べたメモリの行。
    pub(crate) fn memory_text(&self, entry_id: &str, name: &str) -> Result<String, Error> {
        let path = self.memory_file(entry_id, name).ok_or(Error::NotFound)?;
        if fs::metadata(&path)?.len() > MAX_MEMORY {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge).into());
        }
        Ok(mask(&String::from_utf8_lossy(&fs::read(&path)?)))
    }
}
