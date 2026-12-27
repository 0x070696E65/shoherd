//! OS の言語から、画面の言語を選ぶ。

/// 対応する言語のコード。対応していなければ英語にする。
pub fn supported(locale: &str) -> &'static str {
    let locale = locale.replace('_', "-").to_ascii_lowercase();
    let mut parts = locale.split(['-', '.', '@']);
    match parts.next().unwrap_or_default() {
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "pt" => "pt",
        "it" => "it",
        "es" => "es",
        "zh" => {
            let mut rest = parts;
            // 字体の指定があれば、地域より優先する（`zh-Hans-HK` は簡体字）。
            match rest.next() {
                Some("hant" | "tw" | "hk" | "mo") => "zh-Hant",
                _ => "zh-Hans",
            }
        }
        _ => "en",
    }
}

/// 設定の値から、実際に使う言語を決める。
pub fn resolve(setting: &str, system: &str) -> &'static str {
    supported(if setting == "auto" { system } else { setting })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_language_is_matched_to_a_supported_one() {
        for (locale, expected) in [
            ("ja-JP", "ja"),
            ("ja_JP.UTF-8", "ja"),
            ("zh-TW", "zh-Hant"),
            ("zh-HK", "zh-Hant"),
            ("zh-Hant-TW", "zh-Hant"),
            ("zh-CN", "zh-Hans"),
            ("zh-Hans-HK", "zh-Hans"),
            ("zh", "zh-Hans"),
            ("pt-BR", "pt"),
            ("de-DE", "en"),
            ("C", "en"),
            ("", "en"),
        ] {
            assert_eq!(supported(locale), expected, "{locale}");
        }
        assert_eq!(resolve("auto", "ko-KR"), "ko");
        assert_eq!(resolve("fr", "ko-KR"), "fr");
        assert_eq!(resolve("zh-Hant", "ko-KR"), "zh-Hant");
    }
}
