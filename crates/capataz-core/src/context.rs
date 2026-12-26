//! 会話のうち、今エージェントに送られている内容。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::mask::mask;
use crate::session::Millis;

/// 画面に出す、ツールの結果とメッセージの1件の長さ。全文はファイルに書き出して見せる。
const SHOWN: usize = 4000;
/// 画像1枚の目安。大きさによって変わるが、記録からは分からない。
pub const IMAGE_TOKENS: u64 = 1500;

/// 画面とファイルに並べる順。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PartKind {
    System,
    Tools,
    /// `CLAUDE.md` や `AGENTS.md`
    Instructions,
    /// スキルや MCP の説明など、始めに渡される指示
    Skills,
    /// リマインダーなど、会話の途中で足された文
    Added,
    /// ツールの呼び出しと、その結果
    Results,
    /// 利用者とエージェントの発言
    Messages,
    /// 直近の圧縮で、それまでの会話の代わりに入れられた要約
    Summary,
    /// 前の圧縮で作られた要約。もう送られていない
    PastSummaries,
}

impl PartKind {
    const ALL: [Self; 9] = [
        Self::System,
        Self::Tools,
        Self::Instructions,
        Self::Skills,
        Self::Added,
        Self::Results,
        Self::Messages,
        Self::Summary,
        Self::PastSummaries,
    ];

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextEntry {
    /// 項目の中で一意。読み直しても、同じものなら変わらない
    pub id: String,
    /// メッセージだけにある
    pub author: Option<Author>,
    pub title: Option<String>,
    pub at: Option<Millis>,
    /// `None` なら、暗号化されていて読めない
    pub text: Option<String>,
    /// 長いので、続きを省いた
    pub cut: bool,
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

impl Context {
    /// 画面に送る分を減らす。
    pub fn shorten(&mut self) {
        let is_long = |kind| matches!(kind, PartKind::Results | PartKind::Messages);
        let parts = self.parts.iter_mut().filter(|part| is_long(part.kind));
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
    pub fn add_message(
        &mut self,
        author: Author,
        title: Option<String>,
        at: Option<Millis>,
        text: &str,
    ) {
        self.add(PartKind::Messages, title, at, text);
        let messages = self.parts.get_mut(&PartKind::Messages);
        if let Some(added) = messages.and_then(|part| part.entries.last_mut()) {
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
        });
    }

    pub fn finish(mut self, tokens: Option<u64>, limit: Option<u64>) -> Context {
        if let Some(past) = self.parts.get_mut(&PartKind::PastSummaries) {
            past.weight = 0;
            // 読み返すのは近いものからなので、新しい順に並べる。
            past.entries.reverse();
        }
        let whole: u64 = self.parts.values().map(|part| part.weight).sum();
        let share = |weight: u64| match tokens {
            Some(tokens) if whole > 0 => {
                u64::try_from(u128::from(weight) * u128::from(tokens) / u128::from(whole))
                    .unwrap_or(weight)
            }
            _ => weight,
        };
        let parts = PartKind::ALL.into_iter().filter_map(|kind| {
            let part = self.parts.remove(&kind).unwrap_or_default();
            (part.count > 0 || kind.is_always_sent()).then(|| ContextPart {
                kind,
                tokens: share(part.weight),
                count: part.count,
                entries: part.entries,
            })
        });
        Context {
            tokens,
            limit,
            parts: parts.collect(),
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
        draft.add_message(Author::User, None, None, &"a".repeat(1000));
        draft.weigh(PartKind::Messages, 50);
        let context = draft.finish(Some(8000), Some(200_000));
        let parts: Vec<_> = (context.parts.iter())
            .map(|part| (part.kind, part.tokens, part.count))
            .collect();
        assert_eq!(
            parts,
            [
                (PartKind::System, 0, 0),
                (PartKind::Tools, 0, 0),
                (PartKind::Added, 2000, 1),
                (PartKind::Messages, 6000, 1),
                (PartKind::PastSummaries, 0, 1),
            ]
        );
        assert_eq!(estimate("abcdé日本"), 4);
    }

    #[test]
    fn past_summaries_are_listed_from_the_newest() {
        let mut draft = ContextDraft::default();
        for at in [1, 2, 3] {
            draft.add(PartKind::PastSummaries, None, Some(at), "a");
            draft.add(PartKind::Added, None, Some(at), "a");
        }
        let context = draft.finish(None, None);
        let times = |kind| {
            let part = context.parts.iter().find(|part| part.kind == kind);
            let entries = part.into_iter().flat_map(|part| &part.entries);
            entries.filter_map(|entry| entry.at).collect::<Vec<_>>()
        };
        assert_eq!(times(PartKind::PastSummaries), [3, 2, 1]);
        assert_eq!(times(PartKind::Added), [1, 2, 3]);
    }

    #[test]
    fn an_entry_keeps_its_id_when_others_are_gone() {
        let ids = |times: &[Millis]| {
            let mut draft = ContextDraft::default();
            for at in times {
                draft.add(PartKind::Added, None, Some(*at), "a");
            }
            let context = draft.finish(None, None);
            let entries = context.parts.into_iter().flat_map(|part| part.entries);
            entries.map(|entry| entry.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&[1, 2, 2, 3]), ["1-0", "2-0", "2-1", "3-0"]);
        assert_eq!(ids(&[2, 2, 3]), ["2-0", "2-1", "3-0"]);
    }

    #[test]
    fn secrets_are_hidden_and_only_results_and_messages_are_shortened() {
        let mut draft = ContextDraft::default();
        let long = "あ".repeat(SHOWN + 1);
        draft.add(PartKind::System, None, None, &long);
        draft.add(PartKind::Results, None, None, &long);
        draft.add(PartKind::Results, None, None, "password=hunter2");
        draft.add_message(Author::Agent, None, None, &long);
        draft.add_unreadable(PartKind::Summary, None, 10);
        let mut context = draft.finish(None, None);
        context.shorten();
        let entries: Vec<_> = context
            .parts
            .iter()
            .flat_map(|part| &part.entries)
            .collect();
        assert_eq!(entries[0].text.as_ref(), Some(&long));
        assert!(entries[1].cut && !entries[2].cut);
        assert_eq!(entries[1].text, Some("あ".repeat(SHOWN)));
        assert_eq!(entries[2].text.as_deref(), Some("password=***"));
        assert!(entries[3].cut && entries[3].author == Some(Author::Agent));
        assert_eq!(entries[4].text, None);
    }
}
