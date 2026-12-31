//! ID を指定した会話の、今送られている内容の要約。

use std::fmt;
use std::io;

use shoherd_adapters::{FoundConversation, HarnessHomes, find_conversations, read_context};
use shoherd_core::{ContextReport, Harness};

use crate::settings::Settings;

const HARNESSES: [Harness; 5] = [
    Harness::ClaudeCode,
    Harness::Codex,
    Harness::Agy,
    Harness::Grok,
    Harness::OpenCode,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportError {
    /// ID に使わない文字がある
    InvalidSelector,
    UnsupportedProvider(String),
    /// 設定で監視を切っているツール
    Disabled(Harness),
    NotFound,
    /// 同じ ID が複数のツールにある。`<ツール>:<ID>` の一覧
    Ambiguous(Vec<String>),
    /// 読めない記録がある。場所は含めない
    Unreadable(Harness, io::ErrorKind),
}

impl ReportError {
    /// プログラムで見分けるための名前。
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidSelector => "invalid-session-id",
            Self::UnsupportedProvider(_) => "unsupported-provider",
            Self::Disabled(_) => "provider-disabled",
            Self::NotFound => "session-not-found",
            Self::Ambiguous(_) => "session-ambiguous",
            Self::Unreadable(..) => "session-unreadable",
        }
    }
}

impl fmt::Display for ReportError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let supported = HARNESSES.map(Harness::key).join(", ");
        match self {
            Self::InvalidSelector => write!(
                out,
                "a session ID is <ID> or <tool>:<ID>, made of letters, digits, '-', '_' and '.'"
            ),
            Self::UnsupportedProvider(name) => {
                write!(out, "unsupported tool '{name}'; supported: {supported}")
            }
            Self::Disabled(harness) => write!(
                out,
                "monitoring of {} is turned off in ShoHerd's settings",
                harness.label()
            ),
            Self::NotFound => write!(
                out,
                "no session with this ID (Claude Code, Codex, and OpenCode subagents, compressed logs, and tools turned off in the settings are not searched)"
            ),
            Self::Ambiguous(candidates) => write!(
                out,
                "more than one tool has this ID; pass one of: {}",
                candidates.join(", ")
            ),
            Self::Unreadable(harness, kind) => {
                write!(out, "cannot read {} data: {kind}", harness.label())
            }
        }
    }
}

impl std::error::Error for ReportError {}

/// `selector` は、一覧の行の ID（`<ツール>:<セッション ID>`）か、セッション ID だけ。
pub fn context_report(
    homes: &HarnessHomes,
    settings: &Settings,
    selector: &str,
) -> Result<ContextReport, ReportError> {
    let (named, id) = parse(selector)?;
    let is_on = |harness| match harness {
        Harness::ClaudeCode => settings.claude_code,
        Harness::Codex => settings.codex,
        Harness::Agy => settings.agy,
        Harness::Grok => settings.grok,
        Harness::OpenCode => settings.opencode,
    };
    if let Some(harness) = named.filter(|harness| !is_on(*harness)) {
        return Err(ReportError::Disabled(harness));
    }

    let mut found = Vec::new();
    let mut failure = None;
    let searched = HARNESSES.into_iter().filter(|harness| is_on(*harness));
    for harness in searched.filter(|harness| named.is_none_or(|one| one == *harness)) {
        match find_conversations(homes, harness, id) {
            // 画面と同じく、最後に書かれた記録を読む。
            Ok(logs) => found.extend(newest(logs).map(|log| (harness, log))),
            Err(error) => failure = Some(ReportError::Unreadable(harness, error.kind())),
        }
    }
    let (harness, log) = match &found[..] {
        [] => return Err(failure.unwrap_or(ReportError::NotFound)),
        [one] => one,
        many => {
            let ids = many.iter().map(|(one, _)| format!("{}:{id}", one.key()));
            return Err(ReportError::Ambiguous(ids.collect()));
        }
    };
    let context = read_context(*harness, &log.path)
        .map_err(|error| ReportError::Unreadable(*harness, error.kind()))?;
    Ok(ContextReport::new(*harness, id, &context))
}

fn newest(logs: Vec<FoundConversation>) -> Option<FoundConversation> {
    logs.into_iter().max_by_key(|log| log.modified_at)
}

fn parse(selector: &str) -> Result<(Option<Harness>, &str), ReportError> {
    let (name, id) = match selector.split_once(':') {
        Some((name, id)) => (Some(name), id),
        None => (None, selector),
    };
    let is_word = |word: &str| {
        let is_allowed = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        !word.is_empty() && !word.starts_with('.') && word.chars().all(is_allowed)
    };
    if !is_word(id) || name.is_some_and(|name| !is_word(name)) {
        return Err(ReportError::InvalidSelector);
    }
    let harness = name.map(|name| {
        let found = HARNESSES.into_iter().find(|one| one.key() == name);
        found.ok_or_else(|| ReportError::UnsupportedProvider(name.to_owned()))
    });
    Ok((harness.transpose()?, id))
}
