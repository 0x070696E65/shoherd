//! 今送られている内容の、量だけの要約。
//!
//! 会話の文、ツールの引数と結果、ファイルの場所は入れない。外に出してよいのは、種類、数、量と、
//! ツールの名前だけ。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::context::{Context, ContextPart, PartKind};
use crate::{Harness, mask};

/// 出力の形の版。項目の意味を変えるか、項目を除くときに上げる。
const SCHEMA_VERSION: u32 = 1;
/// 名前がないか、名前に見えないツール。
const UNNAMED: &str = "(unknown)";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextReport {
    pub schema_version: u32,
    pub harness: Harness,
    pub session_id: String,
    /// ハーネスが記録した合計
    pub total: Count,
    /// 送れる上限
    pub limit: Count,
    /// `categories` と `tools` の量の出し方。どちらも目安
    pub estimate: Estimate,
    pub categories: Vec<CategoryReport>,
    pub tools: Vec<ToolReport>,
}

/// ハーネスが記録した値。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Count {
    pub tokens: Option<u64>,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Recorded,
    Unavailable,
}

impl From<Option<u64>> for Count {
    fn from(tokens: Option<u64>) -> Self {
        let source = match tokens {
            Some(_) => Source::Recorded,
            None => Source::Unavailable,
        };
        Self { tokens, source }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Estimate {
    /// 記録された合計を、文字数で割り振った
    ShareOfRecordedTotal,
    /// 合計がないので、文字数から数えた
    TextLength,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryReport {
    pub kind: PartKind,
    pub estimated_tokens: u64,
    pub count: usize,
    /// いつも送るのに記録がないものは `false`
    pub recorded: bool,
    /// 前の圧縮の要約は、もう送られていないので `false`
    pub sent: bool,
    pub categories: Vec<CategoryReport>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolReport {
    pub name: String,
    /// 定義の数と量。定義が記録に残らないハーネスでは 0
    pub definitions: usize,
    pub definition_estimated_tokens: u64,
    /// 今送られている呼び出しの数と、引数と結果の量
    pub calls: usize,
    pub call_estimated_tokens: u64,
}

impl ContextReport {
    pub fn new(harness: Harness, session_id: &str, context: &Context) -> Self {
        let estimate = match context.tokens {
            Some(_) => Estimate::ShareOfRecordedTotal,
            None => Estimate::TextLength,
        };
        Self {
            schema_version: SCHEMA_VERSION,
            harness,
            session_id: session_id.to_owned(),
            total: context.tokens.into(),
            limit: context.limit.into(),
            estimate,
            categories: context.parts.iter().map(category).collect(),
            tools: tools(&context.parts),
        }
    }
}

fn category(part: &ContextPart) -> CategoryReport {
    CategoryReport {
        kind: part.kind,
        estimated_tokens: part.tokens,
        count: part.count,
        recorded: part.count > 0,
        sent: part.kind != PartKind::PastSummaries,
        categories: part.parts.iter().map(category).collect(),
    }
}

/// 名前の順に並べた、ツールごとの数と量。
fn tools(parts: &[ContextPart]) -> Vec<ToolReport> {
    let mut found = BTreeMap::new();
    for part in parts
        .iter()
        .flat_map(|part| part.parts.iter().chain([part]))
    {
        for entry in &part.entries {
            match part.kind {
                // 定義の題は、ツールの名前。
                PartKind::Tools => {
                    let tool = named(&mut found, entry.title.as_deref());
                    tool.definitions += 1;
                    tool.definition_estimated_tokens += entry.tokens;
                }
                // 呼び出しの題は `名前: 主な引数`。引数は出さない。
                PartKind::Results => {
                    let title = entry.title.as_deref();
                    let name = title.map(|title| title.split_once(": ").map_or(title, |one| one.0));
                    let tool = named(&mut found, name);
                    tool.calls += 1;
                    tool.call_estimated_tokens += entry.tokens;
                }
                _ => {}
            }
        }
    }
    found.into_values().collect()
}

fn named<'a>(
    found: &'a mut BTreeMap<String, ToolReport>,
    name: Option<&str>,
) -> &'a mut ToolReport {
    let name = name.filter(|name| is_name(name)).unwrap_or(UNNAMED);
    found.entry(name.to_owned()).or_insert_with(|| ToolReport {
        name: name.to_owned(),
        ..ToolReport::default()
    })
}

/// 名前はログに書かれた文なので、場所や秘密情報に見えるものは出さない。
fn is_name(name: &str) -> bool {
    let is_allowed = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    !name.is_empty() && name.len() <= 128 && name.chars().all(is_allowed) && mask(name) == name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::ContextDraft;

    fn report(total: Option<u64>) -> ContextReport {
        let mut draft = ContextDraft::default();
        draft.add(PartKind::PastSummaries, None, None, "昔の要約");
        draft.add(PartKind::Tools, Some("Bash".into()), None, &"a".repeat(400));
        let title = Some("Bash: cat /home/someone/secret: now".into());
        draft.add(PartKind::Results, title, None, &"a".repeat(800));
        draft.add(
            PartKind::Results,
            Some("Bash".into()),
            None,
            &"a".repeat(400),
        );
        let path = Some("/home/someone/bin/tool".into());
        draft.add(PartKind::Results, path, None, &"a".repeat(400));
        let context = draft.finish(Harness::ClaudeCode, total, Some(9000));
        ContextReport::new(Harness::ClaudeCode, "s1", &context)
    }

    #[test]
    fn only_names_counts_and_amounts_are_reported() {
        let report = report(Some(5000));
        let tool = |name: &str, definitions, defined, calls, called| ToolReport {
            name: name.into(),
            definitions,
            definition_estimated_tokens: defined,
            calls,
            call_estimated_tokens: called,
        };
        assert_eq!(
            report.tools,
            [tool(UNNAMED, 0, 0, 1, 1000), tool("Bash", 1, 1000, 2, 3000)]
        );
        assert_eq!(report.total, Count::from(Some(5000)));
        assert_eq!(report.estimate, Estimate::ShareOfRecordedTotal);
        let json = serde_json::to_string(&report).unwrap();
        for hidden in ["/home", "secret", "昔", "aaaa"] {
            assert!(!json.contains(hidden), "{hidden}");
        }
        let past = report.categories.last().unwrap();
        assert_eq!((past.sent, past.estimated_tokens), (false, 0));
        let system = &report.categories[1];
        assert_eq!((system.kind, system.recorded), (PartKind::System, false));
    }

    #[test]
    fn without_a_recorded_total_amounts_come_from_the_text() {
        let report = report(None);
        assert_eq!(report.total.source, Source::Unavailable);
        assert_eq!(report.estimate, Estimate::TextLength);
        assert_eq!(report.tools[1].definition_estimated_tokens, 100);
        assert_eq!(report.tools[1].call_estimated_tokens, 300);
    }
}
