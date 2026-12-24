//! 秘密情報らしい文字列を伏せ字にする。

const MASK: &str = "***";

/// この文字列で始まる語は、丸ごと秘密情報とみなす。
const TOKEN_PREFIXES: &[&str] = &[
    "sk-",
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xapp-",
    "AKIA",
    "ASIA",
    "AIza",
    "ya29.",
    "npm_",
    "pypi-",
    "hf_",
    "eyJ",
];

/// 名前にこれらを含む変数やオプションの値は伏せる。
const SECRET_NAMES: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "credential",
    "apikey",
    "api_key",
    "api-key",
    "access_key",
    "access-key",
    "private_key",
    "private-key",
    "authorization",
];

pub fn mask(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_private_key = false;
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if in_private_key {
            in_private_key = !line.contains("-----END");
            continue;
        }
        if let Some(at) = line
            .find("-----BEGIN")
            .filter(|_| line.contains("PRIVATE KEY"))
        {
            out.push_str(&line[..at]);
            out.push_str(MASK);
            in_private_key = !line.contains("-----END");
            continue;
        }
        mask_line(&mut out, line);
    }
    out
}

fn mask_line(out: &mut String, line: &str) {
    // 直前の語が `--token` や `Bearer` のとき、次の語を伏せる。
    let mut hide_next = false;
    let mut rest = line;
    while !rest.is_empty() {
        let blank = rest.len() - rest.trim_start().len();
        out.push_str(&rest[..blank]);
        rest = &rest[blank..];
        let end = word_end(rest);
        let word = &rest[..end];
        rest = &rest[end..];
        if word.is_empty() {
            break;
        }

        let bare = trim_quotes(word);
        if hide_next && !matches!(bare.to_ascii_lowercase().as_str(), "bearer" | "basic") {
            out.push_str(&word.replace(bare, MASK));
            hide_next = false;
            continue;
        }
        hide_next = expects_secret(bare);
        out.push_str(&mask_word(word));
    }
}

/// 空白までを1語とする。`KEY="a b"` のように、引用符の中の空白では切らない。
fn word_end(text: &str) -> usize {
    let mut quote = None;
    for (at, ch) in text.char_indices() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => {}
            None if ch.is_whitespace() => return at,
            None if matches!(ch, '"' | '\'') && text[..at].ends_with('=') => quote = Some(ch),
            None => {}
        }
    }
    // 引用符が閉じていなければ、普通に空白で区切る。
    if quote.is_some() {
        return text.find(char::is_whitespace).unwrap_or(text.len());
    }
    text.len()
}

fn trim_quotes(word: &str) -> &str {
    let trimmed = word.trim_matches(['"', '\'', '`', ',', ';', '(', ')']);
    if trimmed.is_empty() { word } else { trimmed }
}

fn expects_secret(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    if lower == "bearer" {
        return true;
    }
    let name = lower.trim_end_matches(':');
    (lower.starts_with("--") || lower.ends_with(':')) && is_secret_name(name)
}

fn is_secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SECRET_NAMES.iter().any(|secret| lower.contains(secret))
}

fn mask_word(word: &str) -> String {
    // `NAME=値`。環境変数の書き方（大文字と `_`）なら、名前にかかわらず値を伏せる。
    if let Some((name, value)) = word.split_once('=')
        && !name.contains("://")
    {
        let bare = trim_quotes(name);
        let is_env = bare.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
            && bare
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !value.is_empty() && (is_env || is_secret_name(bare)) {
            return format!("{name}={MASK}");
        }
    }

    if let Some(masked) = mask_url_credentials(word) {
        return masked;
    }

    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while !rest.is_empty() {
        let is_token = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        let start = rest.find(is_token).unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !is_token(c)).unwrap_or(rest.len());
        let part = &rest[..end];
        rest = &rest[end..];
        let known = TOKEN_PREFIXES
            .iter()
            .any(|prefix| part.starts_with(prefix) && part.len() >= prefix.len() + 8);
        out.push_str(if known { MASK } else { part });
    }
    out
}

/// `https://user:pass@host` の認証情報と、クエリの値を伏せる。
fn mask_url_credentials(word: &str) -> Option<String> {
    let (scheme, rest) = word.split_once("://")?;
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(host_end);
    let authority = match authority.rsplit_once('@') {
        Some((_, host)) => format!("{MASK}@{host}"),
        None => authority.to_owned(),
    };
    let tail = match tail.split_once('?') {
        Some((path, query)) => {
            let query: Vec<_> = query
                .split('&')
                .map(|pair| match pair.split_once('=') {
                    Some((name, _)) if is_secret_name(name) || name == "key" || name == "sig" => {
                        format!("{name}={MASK}")
                    }
                    _ => pair.to_owned(),
                })
                .collect();
            format!("{path}?{}", query.join("&"))
        }
        None => tail.to_owned(),
    };
    Some(format!("{scheme}://{authority}{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_secrets_are_hidden() {
        let cases = [
            (
                "curl -H 'Authorization: Bearer abc.def'",
                "curl -H 'Authorization: Bearer ***'",
            ),
            ("use sk-proj-0123456789 now", "use *** now"),
            ("(ghp_0123456789abcdef)", "(***)"),
            ("API_URL=http://localhost pnpm dev", "API_URL=*** pnpm dev"),
            ("DB=\"a b\" run", "DB=*** run"),
            ("tool --password hunter2 -v", "tool --password *** -v"),
            ("tool --token=abc", "tool --token=***"),
            ("password: hunter2", "password: ***"),
            (
                "git clone https://me:pw@example.com/a.git",
                "git clone https://***@example.com/a.git",
            ),
            (
                "https://example.com/?q=1&api_key=abc",
                "https://example.com/?q=1&api_key=***",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(mask(input), expected);
        }
    }

    #[test]
    fn private_keys_are_hidden_across_lines() {
        let text = "a\n-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\nb";
        assert_eq!(mask(text), "a\n***\n\n\nb");
    }

    #[test]
    fn ordinary_text_is_unchanged() {
        for text in [
            "pnpm --filter desktop build",
            "テストは全18件  通過しました。",
            "Edit: src/auth/token.ts",
            "a = b",
            "sk-1",
            "it's fine",
        ] {
            assert_eq!(mask(text), text);
        }
    }
}
