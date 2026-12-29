//! ログの文から、一覧に出す1行を作る。

/// 文字のある最初の行。前後の空白は除く。
pub fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

/// Markdown の記号とコードブロックを除く。改行は残す。
pub fn plain_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_code = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        // 表の行は1文だけ抜き出しても意味が通らない。
        if in_code || line.starts_with('|') {
            continue;
        }
        let line = line
            .trim_start_matches(['#', '>'])
            .trim_start()
            .trim_start_matches("- ")
            .trim_start_matches("* ");
        push_inline(&mut out, without_number(line));
        out.push('\n');
    }
    out
}

/// 番号付きの一覧の、行頭の番号を外す。`2026. ` のような年は残す。
fn without_number(line: &str) -> &str {
    let rest = line.trim_start_matches(|ch: char| ch.is_ascii_digit());
    let digits = line.len() - rest.len();
    let body = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "));
    body.filter(|_| (1..=3).contains(&digits)).unwrap_or(line)
}

/// 強調、コード、リンクの記号を外し、リンクは文字だけを残す。
fn push_inline(out: &mut String, line: &str) {
    let mut rest = line;
    while let Some(ch) = rest.chars().next() {
        if let Some((label, after)) = link(rest) {
            push_inline(out, label);
            rest = after;
            continue;
        }
        if rest.starts_with("**") || rest.starts_with("__") {
            rest = &rest[2..];
            continue;
        }
        if ch != '`' {
            out.push(ch);
        }
        rest = &rest[ch.len_utf8()..];
    }
}

fn link(text: &str) -> Option<(&str, &str)> {
    let body = text.strip_prefix('[')?;
    let (label, rest) = body.split_once("](")?;
    if label.contains(['[', ']']) {
        return None;
    }
    let (_, after) = rest.split_once(')')?;
    Some((label, after))
}

/// 最初の1文。文字のない行だけなら `None`。
pub fn display_line(text: &str) -> Option<String> {
    let plain = plain_text(text);
    let line = plain
        .lines()
        .map(str::trim)
        .find(|line| line.chars().any(char::is_alphanumeric))?;
    Some(first_sentence(line).to_owned())
}

fn first_sentence(line: &str) -> &str {
    sentence_end(line).map_or(line, |end| line[..end].trim())
}

pub(crate) fn last_sentence(line: &str) -> &str {
    let mut rest = line;
    while let Some(end) = sentence_end(rest) {
        if rest[end..].trim().is_empty() {
            break;
        }
        rest = &rest[end..];
    }
    rest.trim()
}

/// 文の終わりの位置。`3.5` や `main.rs` で切らないよう、半角の記号は空白が続くときだけ数える。
fn sentence_end(line: &str) -> Option<usize> {
    let mut chars = line.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        let end = at + ch.len_utf8();
        let next = chars.peek().map(|(_, ch)| *ch);
        let closes = match ch {
            '。' | '？' | '！' => !matches!(next, Some('」' | '』' | '）' | '？' | '！')),
            '.' | '?' | '!' => next.is_some_and(char::is_whitespace),
            _ => false,
        };
        if closes {
            return Some(end);
        }
    }
    None
}

/// AI が付けた名前の長さの上限（文字数）
const MAX_NAME: usize = 40;

/// AI が付けた名前を、画面に出せる短い1行にする。
pub(crate) fn short_name(name: &str) -> String {
    let line = name.lines().next().unwrap_or_default().trim();
    let visible = line.chars().filter(|letter| !letter.is_control());
    visible.take(MAX_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_line_skips_blank_lines() {
        assert_eq!(first_line("\n  \n  直して  \n続き"), Some("直して"));
        assert_eq!(first_line(" \n"), None);
    }

    #[test]
    fn markdown_is_reduced_to_the_first_sentence() {
        let text = "## **テスト**は [18件](https://example.com) 通りました。次は `main.rs` です。";
        assert_eq!(
            display_line(text).as_deref(),
            Some("テストは 18件 通りました。")
        );
    }

    #[test]
    fn the_number_of_a_list_is_not_a_sentence() {
        let first = |text| display_line(text).unwrap();
        assert_eq!(first("1. 577 バイト\n2. 2行"), "577 バイト");
        assert_eq!(first("10) **直した**"), "直した");
        assert_eq!(first("3.5 に上げた"), "3.5 に上げた");
        assert_eq!(first("2026. It began"), "2026.");
    }

    #[test]
    fn code_blocks_and_tables_are_skipped() {
        let text = "```sh\npnpm test\n```\n| a | b |\n---\n完了しました";
        assert_eq!(display_line(text).as_deref(), Some("完了しました"));
        assert_eq!(display_line("```\nx\n```"), None);
    }

    #[test]
    fn periods_inside_words_do_not_end_a_sentence() {
        assert_eq!(
            first_sentence("Fixed main.rs in v1.2. Done."),
            "Fixed main.rs in v1.2."
        );
        assert_eq!(
            last_sentence("Updated a.ts. Shall I go on?"),
            "Shall I go on?"
        );
    }

    #[test]
    fn unmatched_brackets_are_kept() {
        assert_eq!(
            display_line("配列は [1, 2] です").as_deref(),
            Some("配列は [1, 2] です")
        );
    }
}
