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

/// `=` で値を渡すときだけ伏せる短い名前。
const SHORT_NAMES: &[&str] = &["key", "sig", "code", "pass", "pwd"];

/// 次の語か、続く文字がパスワードになる短いオプションと、それを使うコマンド。
const PASSWORD_COMMANDS: &[&str] = &["mysql", "mysqldump", "mysqladmin", "mariadb", "sshpass"];

/// この後ろのパスを知っているだけで投稿できる URL。
const WEBHOOKS: &[&str] = &["hooks.slack.com/", "discord.com/api/webhooks/"];

/// `Authorization: Basic …` のように、値の前に置く方式の名前。
const AUTH_SCHEMES: &[&str] = &["bearer", "basic", "token", "digest", "negotiate"];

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
    let mut previous = "";
    let mut takes_password = false;
    let mut rest = line;
    loop {
        let blank = rest.len() - rest.trim_start().len();
        out.push_str(&rest[..blank]);
        rest = &rest[blank..];
        if rest.is_empty() {
            break;
        }
        // `password = 値` のように、名前と値の間に空白がある書き方。
        let assigned = rest.starts_with(['=', ':']) && hides_value(trim_marks(previous), '=');
        // `sh -ceu "…"` のように中身がコマンドなら、空白で切って1語ずつ見る。
        let is_login = takes_login(previous) && rest[..word_end(rest, true)].contains(':');
        let has_attached = !attached_option(rest, takes_password).is_empty();
        let end = word_end(rest, hide_next || assigned || is_login || has_attached);
        let word = &rest[..end];
        rest = &rest[end..];

        let bare = trim_marks(word);
        // `Authorization:Bearer` や `"--password` のように、前に付いた文字を除いた部分で見る。
        let last = bare
            .rsplit(['"', '\'', '`', '=', ':'])
            .next()
            .unwrap_or(bare);
        match word.find(|c| c != ':' && c != '=') {
            None if assigned => {
                out.push_str(word);
                hide_next = true;
                previous = word;
                continue;
            }
            Some(at) if assigned => {
                let value = trim_marks(&word[at..]);
                // 方式の名前は残し、次の語を伏せる。
                hide_next = is_auth_scheme(value);
                let mask = if hide_next { value } else { MASK };
                out.push_str(&word[..at]);
                out.push_str(&word[at..].replacen(value, mask, 1));
                previous = word;
                continue;
            }
            _ => {}
        }
        takes_password = PASSWORD_COMMANDS.contains(&bare.rsplit('/').next().unwrap_or(bare))
            || takes_password && !matches!(word, "|" | "||" | "&&" | ";");
        let option = attached_option(word, takes_password);
        if is_login || !option.is_empty() {
            out.push_str(option);
            out.push_str(MASK);
            // 語の全体を囲む引用符は閉じておく。
            if option.starts_with('"') {
                out.push('"');
            }
            hide_next = false;
            previous = word;
            continue;
        }
        let names_secret = previous == "set" && is_secret_name(bare);
        previous = word;
        if hide_next && !is_auth_scheme(bare) {
            out.push_str(&word.replacen(bare, MASK, 1));
            hide_next = false;
            continue;
        }
        let follows_name = last.len() < bare.len() && is_auth_scheme(last);
        hide_next = hide_next
            || last.eq_ignore_ascii_case("bearer")
            || follows_name
            || expects_secret(bare)
            || names_secret
            || takes_password && word == "-p";
        out.push_str(&mask_word(word));
    }
}

/// `curl -u name:password` のように、次の語でログイン情報を渡すオプション。`-su` のような束ねた形も含む。
fn takes_login(word: &str) -> bool {
    let short = |flags: &str| {
        flags.ends_with(['u', 'U']) && flags.bytes().all(|byte| byte.is_ascii_alphabetic())
    };
    matches!(word, "--user" | "--proxy-user") || word.strip_prefix('-').is_some_and(short)
}

/// `-uname:password` や `mysql -ppassword` のように、値が続けて付くオプション。値の手前までを返す。
fn attached_option(text: &str, takes_password: bool) -> &str {
    let bare = text.trim_start_matches('"');
    let quotes = text.len() - bare.len();
    let end = if quotes > 0 {
        closing_quote(bare, "\"").unwrap_or(bare.len())
    } else {
        word_end(bare, true)
    };
    let first = &bare[..end];
    let login = ["--user=", "--proxy-user=", "-u", "-U"]
        .into_iter()
        .find(|option| bare.starts_with(option) && first.contains(':'));
    let password = Some("-p")
        .filter(|option| takes_password && first.len() > option.len() && first.starts_with(option));
    &text[..login.or(password).map_or(0, |option| quotes + option.len())]
}

fn is_auth_scheme(word: &str) -> bool {
    AUTH_SCHEMES
        .iter()
        .any(|scheme| word.eq_ignore_ascii_case(scheme))
}

/// 空白までを1語とする。伏せる値を囲む引用符の中の空白では切らない。
fn word_end(text: &str, is_value: bool) -> usize {
    let mut in_value = is_value;
    let mut at = 0;
    while let Some(ch) = text[at..].chars().next() {
        if in_value && let Some(quote) = opening_quote(&text[at..]) {
            at += quote.len();
            // 引用符が閉じていなければ、値の続きがどこまでか分からない。行の終わりまでを1語とする。
            let Some(end) = closing_quote(&text[at..], quote) else {
                return text.len();
            };
            at += end;
            at += text[at..].find(['"', '\'']).map_or(0, |mark| mark + 1);
            continue;
        }
        if ch.is_whitespace() {
            return at;
        }
        if matches!(ch, '=' | ':') {
            in_value = in_value || hides_value(&text[..at], ch);
        }
        at += ch.len_utf8();
    }
    text.len()
}

/// `text` の末尾の名前に続く値を伏せるか。
fn hides_value(text: &str, separator: char) -> bool {
    let text = text.trim_end_matches(['"', '\'', '\\']);
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_name(*c))
        .last()
        .map_or(text.len(), |(at, _)| at);
    let name = &text[start..];
    if is_secret_name(name) {
        return true;
    }
    // 環境変数の書き方（大文字と `_`）なら、名前にかかわらず値を伏せる。
    let is_env = name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    separator == '=' && (is_env || SHORT_NAMES.contains(&name.trim_start_matches('-')))
}

fn trim_marks(word: &str) -> &str {
    let trimmed = word.trim_matches(['"', '\'', '`', '\\', ',', ';', '(', ')', '{', '}']);
    if trimmed.is_empty() { word } else { trimmed }
}

/// `--password` や `Authorization:` のように、次の語が値になる書き方。
fn expects_secret(word: &str) -> bool {
    if let Some(name) = word.strip_suffix(':') {
        return hides_value(name, ':');
    }
    if let Some(name) = word.strip_suffix('=') {
        return is_secret_name(name);
    }
    let last = word.rsplit(['"', '\'', '`', '=']).next().unwrap_or(word);
    last.starts_with("--") && (is_secret_name(last) || last == "--pass")
}

fn is_secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SECRET_NAMES.iter().any(|secret| lower.contains(secret))
}

fn mask_word(word: &str) -> String {
    mask_tokens(&mask_pairs(&mask_user_info(word)))
}

/// `https://user:pass@host` の認証情報。
fn mask_user_info(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let mut end = after
            .find(['/', '?', '#', '"', '\''])
            .unwrap_or(after.len());
        // 記号をそのまま含むパスワードでは、`/` より後ろに `@` がある。
        let port = after[..end].split_once(':').map(|(_, port)| port);
        let is_port = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        if !after[..end].contains('@') && port.is_some_and(|port| !is_port(port)) {
            end = after.rfind('@').map_or(end, |at| {
                let host = &after[at..];
                at + host.find(['/', '?', '#', '"', '\'']).unwrap_or(host.len())
            });
        }
        if let Some(webhook) = WEBHOOKS.iter().find(|start| after.starts_with(**start)) {
            out.push_str(webhook);
            out.push_str(MASK);
            rest = after
                .find(['"', '\'', ')', '>'])
                .map_or("", |at| &after[at..]);
            continue;
        }
        let (authority, tail) = after.split_at(end);
        match authority.rsplit_once('@') {
            Some((_, host)) => {
                out.push_str(MASK);
                out.push('@');
                out.push_str(host);
            }
            None => out.push_str(authority),
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// `NAME=値`、`"name":"値"`、`?name=値&…` の値。
fn mask_pairs(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut done = 0;
    while let Some(found) = word[done..].find(['=', ':']) {
        let at = done + found;
        let separator = if word[at..].starts_with('=') {
            '='
        } else {
            ':'
        };
        out.push_str(&word[done..=at]);
        done = at + 1;
        let value = &word[done..];
        // 方式の名前は残し、次の語を伏せる。
        if value.is_empty()
            || is_auth_scheme(trim_marks(value))
            || !hides_value(&word[..at], separator)
        {
            continue;
        }

        let before = &word[..at];
        let quote = opening_quote(value);
        let end = match quote {
            Some(quote) => closing_quote(&value[quote.len()..], quote).map(|at| quote.len() + at),
            None if before.contains(['?', '#']) => value.find(['&', '#']),
            None if before.contains('{') => value.find([',', '}']),
            None => None,
        }
        .unwrap_or(value.len());
        if let Some(quote) = quote {
            out.push_str(quote);
        }
        out.push_str(MASK);
        done += end;
    }
    out.push_str(&word[done..]);
    out
}

/// 値を囲む引用符。`"{\"name\":\"値\"}"` のように、文字列の中でエスケープした形も含む。
fn opening_quote(text: &str) -> Option<&'static str> {
    ["\"", "'", "\\\""]
        .into_iter()
        .find(|quote| text.starts_with(quote))
}

/// `value`（始めの引用符より後）で、引用符を閉じる位置。
fn closing_quote(value: &str, quote: &str) -> Option<usize> {
    let mark = if quote == "'" { '\'' } else { '"' };
    value.match_indices(mark).find_map(|(at, _)| {
        let slashes = at - value[..at].trim_end_matches('\\').len();
        match quote {
            "'" => Some(at),
            "\"" => slashes.is_multiple_of(2).then_some(at),
            // 値の中の引用符は `\\\"` になる。`\"` は値の終わり、`"` は外側の文字列の終わり。
            _ if slashes.is_multiple_of(2) => Some(at),
            _ => (slashes % 4 == 1).then_some(at - 1),
        }
    })
}

/// 決まった文字列で始まるトークン。
fn mask_tokens(word: &str) -> String {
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
            ("DB=\"a b\" run", "DB=\"***\" run"),
            ("tool --password hunter2 -v", "tool --password *** -v"),
            ("tool --token=abc", "tool --token=***"),
            ("password: hunter2", "password: ***"),
            (
                "Authorization: Basic dXNlcjpwYXNz",
                "Authorization: Basic ***",
            ),
            ("Authorization: token abc123", "Authorization: token ***"),
            ("Authorization:abc123", "Authorization:***"),
            ("tool --password \"a b\" -v", "tool --password \"***\" -v"),
            ("tool --password \"a b", "tool --password \"***"),
            (
                "{\"password\":\"a b\",\"n\":1}",
                "{\"password\":\"***\",\"n\":1}",
            ),
            ("{\"api_key\": \"abc\"}", "{\"api_key\": \"***\"}"),
            (
                "https://example.com/cb#access_token=abc&n=1",
                "https://example.com/cb#access_token=***&n=1",
            ),
            (
                "https://example.com/sk-proj-0123456789",
                "https://example.com/***",
            ),
            ("Authorization:Bearer abc123", "Authorization:Bearer ***"),
            (
                "Authorization:Basic abc123 -v",
                "Authorization:Basic *** -v",
            ),
            ("msg=\"--password hunter2\"", "msg=\"--password ***\""),
            ("msg=\"use Bearer abc", "msg=\"use Bearer ***"),
            ("tool --password=a&b,c}d", "tool --password=***"),
            (
                "tool --password=\"a\\\" b\" -v",
                "tool --password=\"***\" -v",
            ),
            ("KEY=ab\"c d\" run", "KEY=*** run"),
            (
                r#"curl -d "{\"password\":\"abc\",\"n\":1}" x"#,
                r#"curl -d "{\"password\":\"***\",\"n\":1}" x"#,
            ),
            (
                r#"curl -d "{\"password\": \"a \\\" b\", \"n\": 1}" x"#,
                r#"curl -d "{\"password\": \"***\", \"n\": 1}" x"#,
            ),
            (
                r#"sh -c "tool --password \"a b\" -v""#,
                r#"sh -c "tool --password \"***\" -v""#,
            ),
            ("DATABASE_URL=postgres://u:p@db/app?a=1", "DATABASE_URL=***"),
            (
                "git clone https://me:pw@example.com/a.git",
                "git clone https://***@example.com/a.git",
            ),
            ("password = hunter2", "password = ***"),
            ("password= hunter2", "password= ***"),
            ("password =hunter2", "password =***"),
            ("password =\"a b\" c", "password =\"***\" c"),
            ("api_key = \"a b\" # x", "api_key = \"***\" # x"),
            ("const token = \"abc\";", "const token = \"***\";"),
            ("secret := abc", "secret := ***"),
            ("export A_TOKEN = x y", "export A_TOKEN = *** y"),
            ("password : hunter2", "password : ***"),
            (
                "aws configure set aws_secret_access_key abc",
                "aws configure set aws_secret_access_key ***",
            ),
            (
                "curl -u me:pw https://a.example",
                "curl -u *** https://a.example",
            ),
            (
                "curl -ume:pw https://a.example",
                "curl -u*** https://a.example",
            ),
            ("curl -su me:pw x", "curl -su *** x"),
            ("curl --user=me:pw x", "curl --user=*** x"),
            ("curl -u \"me:p w\" x", "curl -u *** x"),
            ("curl \"-ume:p w\" x", "curl \"-u***\" x"),
            ("curl --user=\"me:p w\" x", "curl --user=*** x"),
            ("curl \"-ume me:p w\" x", "curl \"-u***\" x"),
            ("curl --user=\"a b:p w\" x", "curl --user=*** x"),
            ("mysql \"-pa b\" db", "mysql \"-p***\" db"),
            ("mysql -pa=\"b c\" db", "mysql -p*** db"),
            ("Authorization :Bearer abc", "Authorization :Bearer ***"),
            ("Authorization =Basic abc -v", "Authorization =Basic *** -v"),
            (
                "sh -ceu \"tool --password hunter2\"",
                "sh -ceu \"tool --password ***\"",
            ),
            ("sh -ceu 'mysql -psecret db'", "sh -ceu 'mysql -p*** db'"),
            ("tool --pass pw -v", "tool --pass *** -v"),
            ("tool --pass=pw -v", "tool --pass=*** -v"),
            ("mysql -uroot -ppw db", "mysql -uroot -p*** db"),
            ("sshpass -p pw ssh a", "sshpass -p *** ssh a"),
            (
                "open postgres://u:p/w@host/db",
                "open postgres://***@host/db",
            ),
            (
                "curl https://hooks.slack.com/services/T0/B0/abc -d x",
                "curl https://hooks.slack.com/*** -d x",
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
            "src/main.rs:12:3",
            "http://localhost:3000/a?page=2",
            "auth: 直しました",
            "it's fine",
            "pass 12 / fail 0",
            "pass: 12",
            "token の扱いを直す = 完了",
            "docker run -p 3000:3000 app",
            "http://localhost:3000/@scope/a",
            "git -u origin main",
            "set x token",
        ] {
            assert_eq!(mask(text), text);
        }
    }
}
