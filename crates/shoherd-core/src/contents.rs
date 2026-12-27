//! 1つのやりとりで、送った内容と受け取った内容。
//!
//! 通信は暗号化されていて読めないので、会話の記録にあるものを使う。

use serde::Serialize;

use crate::mask::mask;

/// 画面に出す、1件の長さ。
const SHOWN: usize = 300;
/// 秘密情報を伏せるときに読む長さ。途中で切れた値は見分けられないので、出す分より長くする
const READ: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PieceKind {
    /// 利用者の指示
    Prompt,
    /// リマインダーなど、指示に足された文
    Added,
    /// ツールの実行結果
    Result,
    /// エージェントの返事
    Reply,
    Thinking,
    /// ツールの呼び出し
    Call,
    /// ツールに渡したもの
    Input,
    /// ツールから返ったもの
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Piece {
    pub kind: PieceKind,
    /// ツールの名前など
    pub title: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contents {
    /// これまでの会話も、まとめて送り直したか。`false` なら、増えた分だけを送った。記録になければ `None`
    pub is_whole: Option<bool>,
    pub sent: Vec<Piece>,
    pub received: Vec<Piece>,
}

impl Piece {
    pub fn new(kind: PieceKind, title: Option<&str>, text: &str) -> Self {
        Self {
            kind,
            title: title.map(shown),
            text: shown(text),
        }
    }

    /// 分けて届いた、同じ文の続きを足す。
    pub fn extend(&mut self, text: &str) {
        self.text = shown(&format!("{}{text}", self.text));
    }
}

fn shown(text: &str) -> String {
    let text = text.trim();
    let text = first(text, READ).unwrap_or(text);
    let masked = mask(text);
    match first(&masked, SHOWN) {
        Some(start) => format!("{start}…"),
        None => masked,
    }
}

/// `count` 文字より長ければ、そこまで。
fn first(text: &str, count: usize) -> Option<&str> {
    text.char_indices().nth(count).map(|(end, _)| &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_short_and_hides_secrets() {
        let text = format!("curl --token abc123\n{}", "あ".repeat(5000));
        let piece = Piece::new(PieceKind::Result, Some("Bash: --token abc123"), &text);
        assert_eq!(piece.title.as_deref(), Some("Bash: --token ***"));
        assert!(piece.text.starts_with("curl --token ***\nあ"));
        assert_eq!(piece.text.chars().count(), SHOWN + 1);

        let mut reply = Piece::new(PieceKind::Reply, None, "直し");
        reply.extend("ました。");
        assert_eq!(reply.text, "直しました。");
    }
}
