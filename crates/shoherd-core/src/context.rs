//! 会話のうち、今エージェントに送られている内容。

use std::collections::BTreeMap;
use std::mem;

use serde::Serialize;

use crate::Harness;
use crate::mask::mask;
use crate::session::Millis;

/// 画面に出す、ツールの結果とメッセージの1件の長さ。全文はファイルに書き出して見せる。
const SHOWN: usize = 4000;
/// 画像1枚の目安。大きさによって変わるが、記録からは分からない。
pub const IMAGE_TOKENS: u64 = 1500;

/// 送られている内容の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PartKind {
    Tools,
    System,
    /// `CLAUDE.md` や `AGENTS.md`
    Instructions,
    /// 直近の圧縮で、それまでの会話の代わりに入れられた要約
    Summary,
    /// スキルや MCP の説明など、始めに渡される指示
    Skills,
    /// 会話のやりとり。下の3つをまとめたもので、送るときは起きた順に混ざる
    Messages,
    /// 利用者とエージェントの発言
    Remarks,
    /// ツールの呼び出しと、その結果
    Results,
    /// リマインダーなど、会話の途中で足された文
    Added,
    /// 前の圧縮で作られた要約。もう送られていない
    PastSummaries,
}

impl PartKind {
    /// 「メッセージ」の中に並べるもの。
    const IN_MESSAGES: [Self; 3] = [Self::Remarks, Self::Results, Self::Added];

    /// 画面とファイルに並べる順。ハーネスごとの、送る順に合わせる。
    fn sent_by(harness: Harness) -> [Self; 7] {
        let [first, second, third] = match harness {
            Harness::ClaudeCode | Harness::Grok => {
                [Self::Instructions, Self::Summary, Self::Skills]
            }
            Harness::Codex => [Self::Skills, Self::Instructions, Self::Summary],
            Harness::Agy | Harness::OpenCode => [Self::Instructions, Self::Skills, Self::Summary],
        };
        [
            Self::Tools,
            Self::System,
            first,
            second,
            third,
            Self::Messages,
            Self::PastSummaries,
        ]
    }

    /// 文言のキーに使う名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::System => "system",
            Self::Tools => "tools",
            Self::Instructions => "instructions",
            Self::Skills => "skills",
            Self::Added => "added",
            Self::Results => "results",
            Self::Messages => "messages",
            Self::Remarks => "remarks",
            Self::PastSummaries => "past-summaries",
        }
    }

    /// どの会話でも送られるので、なければ記録に残っていないと分かるもの。
    fn is_always_sent(self) -> bool {
        matches!(self, Self::System | Self::Tools)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    /// ハーネスが記録した合計のトークン数。圧縮の直後などは分からない
    pub tokens: Option<u64>,
    /// 送れる上限。記録がなければ `None`
    pub limit: Option<u64>,
    pub parts: Vec<ContextPart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPart {
    pub kind: PartKind,
    /// 合計を、文字数から割り振った目安。もう送られていないものは 0
    pub tokens: u64,
    pub count: usize,
    pub entries: Vec<ContextEntry>,
    /// 「メッセージ」の内訳。ほかの項目では空
    pub parts: Vec<ContextPart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextEntry {
    /// 項目の中で一意。読み直しても、同じものなら変わらない
    pub id: String,
    /// 発言だけにある
    pub author: Option<Author>,
    pub title: Option<String>,
    pub at: Option<Millis>,
    /// `None` なら、暗号化されていて読めない
    pub text: Option<String>,
    /// 長いので、続きを省いた
    pub cut: bool,
    /// この1件の目安。割り振り方は、項目の `tokens` と同じ。要約の出力だけが使い、画面には送らない
    #[serde(skip)]
    pub tokens: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Author {
    User,
    Agent,
}

impl Author {
    /// 文言のキーに使う名前。
    pub fn key(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
        }
    }
}

/// 会話の中の、1つの発言。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Remark {
    pub author: Author,
    /// Grok の一部の記録のように、時刻が残らないこともある
    pub at: Option<Millis>,
    pub text: String,
}

impl Remark {
    /// 秘密の値は、ここで伏せる。
    pub fn new(author: Author, at: Option<Millis>, text: &str) -> Self {
        let text = mask(text.trim());
        Self { author, at, text }
    }
}

impl ContextPart {
    fn messages(parts: Vec<Self>) -> Self {
        Self {
            kind: PartKind::Messages,
            tokens: parts.iter().map(|part| part.tokens).sum(),
            count: parts.iter().map(|part| part.count).sum(),
            entries: Vec::new(),
            parts,
        }
    }
}

impl Context {
    /// 画面に送る分を減らす。
    pub fn shorten(&mut self) {
        let is_long = |kind| matches!(kind, PartKind::Results | PartKind::Remarks);
        let parts = self.parts.iter_mut().flat_map(|part| &mut part.parts);
        let parts = parts.filter(|part| is_long(part.kind));
        for entry in parts.flat_map(|part| &mut part.entries) {
            let Some(text) = &mut entry.text else {
                continue;
            };
            if let Some((end, _)) = text.char_indices().nth(SHOWN) {
                text.truncate(end);
                entry.cut = true;
            }
        }
    }
}

/// ログを読みながら集めるもの。
#[derive(Debug, Default)]
pub struct ContextDraft {
    parts: BTreeMap<PartKind, Gathered>,
}

#[derive(Debug, Default)]
struct Gathered {
    weight: u64,
    count: usize,
    entries: Vec<ContextEntry>,
}

impl ContextDraft {
    pub fn add(&mut self, kind: PartKind, title: Option<String>, at: Option<Millis>, text: &str) {
        self.push(kind, estimate(text), title, at, Some(mask(text)));
    }

    pub fn add_unreadable(&mut self, kind: PartKind, at: Option<Millis>, weight: u64) {
        self.push(kind, weight, None, at, None);
    }

    /// `title` は、送った文の始めが決まり文句で、中身が分からないときに付ける。
    pub fn add_remark(
        &mut self,
        author: Author,
        title: Option<String>,
        at: Option<Millis>,
        text: &str,
    ) {
        self.add(PartKind::Remarks, title, at, text);
        let remarks = self.parts.get_mut(&PartKind::Remarks);
        if let Some(added) = remarks.and_then(|part| part.entries.last_mut()) {
            added.author = Some(author);
        }
    }

    /// 文として見せない分（画像や思考など）の量を足す。
    pub fn weigh(&mut self, kind: PartKind, weight: u64) {
        self.parts.entry(kind).or_default().weight += weight;
    }

    fn push(
        &mut self,
        kind: PartKind,
        weight: u64,
        title: Option<String>,
        at: Option<Millis>,
        text: Option<String>,
    ) {
        let part = self.parts.entry(kind).or_default();
        part.weight += weight;
        part.count += 1;
        let title = title.map(|title| mask(&title));
        // 同じ時刻のものは、出てきた順の番号で分ける。
        let number = part.entries.iter().filter(|one| one.at == at).count();
        part.entries.push(ContextEntry {
            id: format!("{}-{number}", at.unwrap_or_default()),
            author: None,
            title,
            at,
            text,
            cut: false,
            tokens: weight,
        });
    }

    pub fn finish(mut self, harness: Harness, tokens: Option<u64>, limit: Option<u64>) -> Context {
        if let Some(past) = self.parts.get_mut(&PartKind::PastSummaries) {
            past.weight = 0;
        }
        let whole: u64 = self.parts.values().map(|part| part.weight).sum();
        let share = |weight: u64| match tokens {
            Some(tokens) if whole > 0 => {
                u64::try_from(u128::from(weight) * u128::from(tokens) / u128::from(whole))
                    .unwrap_or(weight)
            }
            _ => weight,
        };
        let mut take = |kind| {
            let part = self.parts.remove(&kind).unwrap_or_default();
            let mut entries = part.entries;
            for entry in &mut entries {
                // もう送られていないものは 0。
                entry.tokens = match kind {
                    PartKind::PastSummaries => 0,
                    _ => share(entry.tokens),
                };
            }
            ContextPart {
                kind,
                tokens: share(part.weight),
                count: part.count,
                entries,
                parts: Vec::new(),
            }
        };
        let mut messages = Vec::from(PartKind::IN_MESSAGES.map(&mut take));
        messages.retain(|part| part.count > 0);
        let mut parts = Vec::from(PartKind::sent_by(harness).map(|kind| match kind {
            PartKind::Messages => ContextPart::messages(mem::take(&mut messages)),
            kind => take(kind),
        }));
        parts.retain(|part| part.count > 0 || part.kind.is_always_sent());
        Context {
            tokens,
            limit,
            parts,
        }
    }
}

/// トークン数の目安。英数字は4文字で1つ、日本語などは1文字で1つと数える。
pub fn estimate(text: &str) -> u64 {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    let others = text.chars().filter(|one| !one.is_ascii()).count();
    (ascii.div_ceil(4) + others) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_total_is_shared_by_length_and_past_summaries_take_none() {
        let mut draft = ContextDraft::default();
        draft.add(PartKind::PastSummaries, None, Some(1), &"a".repeat(4000));
        draft.add(PartKind::Added, Some("date".into()), None, &"a".repeat(400));
        draft.add_remark(Author::User, None, None, &"a".repeat(1000));
        draft.weigh(PartKind::Remarks, 50);
        let context = draft.finish(Harness::ClaudeCode, Some(8000), Some(200_000));
        let listed = |parts: &[ContextPart]| -> Vec<_> {
            let parts = parts.iter();
            parts.map(|one| (one.kind, one.tokens, one.count)).collect()
        };
        assert_eq!(
            listed(&context.parts),
            [
                (PartKind::Tools, 0, 0),
                (PartKind::System, 0, 0),
                (PartKind::Messages, 8000, 2),
                (PartKind::PastSummaries, 0, 1),
            ]
        );
        assert_eq!(
            listed(&context.parts[2].parts),
            [(PartKind::Remarks, 6000, 1), (PartKind::Added, 2000, 1)]
        );
        assert_eq!(estimate("abcdé日本"), 4);
    }

    #[test]
    fn parts_are_listed_in_the_order_each_harness_sends_them() {
        use PartKind::{
            Instructions, Messages, PastSummaries, Remarks, Skills, Summary, System, Tools,
        };
        let kinds = |harness| {
            let mut draft = ContextDraft::default();
            for kind in [PastSummaries, Remarks, Skills, Summary, Instructions] {
                draft.add(kind, None, None, "a");
            }
            let context = draft.finish(harness, None, None);
            let kinds: Vec<_> = context.parts.iter().map(|part| part.kind).collect();
            assert_eq!(kinds[..2], [Tools, System]);
            assert_eq!(kinds[5..], [Messages, PastSummaries]);
            kinds[2..5].to_vec()
        };
        let claude = [Instructions, Summary, Skills];
        assert_eq!(kinds(Harness::ClaudeCode), claude);
        assert_eq!(kinds(Harness::Grok), claude);
        assert_eq!(kinds(Harness::Codex), [Skills, Instructions, Summary]);
        assert_eq!(kinds(Harness::Agy), [Instructions, Skills, Summary]);
    }

    #[test]
    fn an_entry_keeps_its_id_when_others_are_gone() {
        let ids = |times: &[Millis]| {
            let mut draft = ContextDraft::default();
            for at in times {
                draft.add(PartKind::Added, None, Some(*at), "a");
            }
            let context = draft.finish(Harness::ClaudeCode, None, None);
            let parts = context.parts.into_iter().flat_map(|part| part.parts);
            let entries = parts.flat_map(|part| part.entries);
            entries.map(|entry| entry.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&[1, 2, 2, 3]), ["1-0", "2-0", "2-1", "3-0"]);
        assert_eq!(ids(&[2, 2, 3]), ["2-0", "2-1", "3-0"]);
    }

    #[test]
    fn secrets_are_hidden_and_only_results_and_remarks_are_shortened() {
        let mut draft = ContextDraft::default();
        let long = "あ".repeat(SHOWN + 1);
        draft.add(PartKind::System, None, None, &long);
        draft.add(PartKind::Results, None, None, &long);
        draft.add(PartKind::Results, None, None, "password=hunter2");
        draft.add_remark(Author::Agent, None, None, &long);
        draft.add_unreadable(PartKind::Summary, None, 10);
        let mut context = draft.finish(Harness::ClaudeCode, None, None);
        context.shorten();
        let entries: Vec<_> = context
            .parts
            .iter()
            .flat_map(|part| part.parts.iter().chain([part]))
            .flat_map(|part| &part.entries)
            .collect();
        assert_eq!(entries[0].text.as_ref(), Some(&long));
        assert_eq!(entries[1].text, None);
        assert!(entries[2].cut && entries[2].author == Some(Author::Agent));
        assert!(entries[3].cut && !entries[4].cut);
        assert_eq!(entries[3].text, Some("あ".repeat(SHOWN)));
        assert_eq!(entries[4].text.as_deref(), Some("password=***"));
    }
}
