//! ID を指定して、会話を1つ探す。
//!
//! 一覧の監視と違い、古い会話も探す。プロセスは調べない。

use std::io;
use std::path::PathBuf;

use shoherd_core::{Harness, Millis};

use crate::{HarnessHomes, LogFile, LogTail, opencode, recent_logs};

/// 見つかった会話。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundConversation {
    /// `read_context` に渡す場所
    pub path: PathBuf,
    pub modified_at: Millis,
}

/// `harness` の、セッション ID が `id` の会話。別のアカウントに写しがあれば、複数になる。
///
/// Claude Code、Codex、OpenCode のサブエージェントの会話は、一覧と同じく除く。
/// agy と Grok は、記録の行だけではサブエージェントと分からないので、除かない。
pub fn find_conversations(
    homes: &HarnessHomes,
    harness: Harness,
    id: &str,
) -> io::Result<Vec<FoundConversation>> {
    if harness == Harness::OpenCode {
        let database = opencode::database(&homes.opencode);
        let found = opencode::updated_at(&database, id)?;
        // `read_context` には、DB の場所の後ろに ID を付けて渡す。
        let path = database.join(id);
        let found = found.map(|modified_at| FoundConversation { path, modified_at });
        return Ok(found.into_iter().collect());
    }

    // Codex のファイル名は、始めた時刻の後ろに ID が付く。
    let is_named = |log: &LogFile| match harness {
        Harness::Codex => log.stem().ends_with(id),
        _ => log.stem() == id,
    };
    let mut found = Vec::new();
    for log in recent_logs(homes, harness, is_named) {
        let mut tail = LogTail::new(harness, log.path.clone());
        tail.update()?;
        let facts = tail.facts();
        // 始まったばかりの記録には、まだ ID がないことがある。
        let is_same =
            facts.session_id == id || (facts.session_id.is_empty() && harness != Harness::Codex);
        if is_same && !facts.is_subagent {
            found.push(FoundConversation {
                path: log.path,
                modified_at: log.modified_at,
            });
        }
    }
    Ok(found)
}
