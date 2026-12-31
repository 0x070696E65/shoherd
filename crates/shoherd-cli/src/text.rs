//! 表示する文。言語も訳も、アプリと同じものを使う。

use jiff::Timestamp;
use jiff::tz::TimeZone;
use shoherd_core::Millis;
use shoherd_service::{Settings, language, message};

#[derive(Clone, Copy)]
pub struct Text(pub &'static str);

impl Text {
    /// アプリの設定で選んだ言語。選んでいなければ OS の言語。
    pub fn new(settings: &Settings) -> Self {
        let system = sys_locale::get_locale().unwrap_or_default();
        Self(language::resolve(&settings.language, &system))
    }

    pub fn get(self, key: &str) -> String {
        // 画面で折り返す位置を示す見えない文字は、端末では空白や四角になることがある。
        message(self.0, key).replace('\u{200b}', "")
    }

    /// `{名前}` に値を入れた文。
    pub fn fill(self, key: &str, values: &[(&str, &str)]) -> String {
        values.iter().fold(self.get(key), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
    }
}

/// 1行に出す文。題やコマンドに含まれる制御文字で、端末を操作されないようにする。
pub fn line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// 何行かの文。改行とタブのほかの制御文字を除く。
pub fn block(text: &str) -> String {
    let is_unsafe = |one: char| one.is_control() && one != '\n' && one != '\t';
    text.replace("\r\n", "\n").replace(is_unsafe, " ")
}

/// ないものを除き、空白2つで区切る。
pub fn joined(items: &[&str]) -> String {
    let items = items.iter().copied().filter(|item| !item.is_empty());
    items.collect::<Vec<_>>().join("  ")
}

/// 今年なら月と日から、それより前なら年から始まる日時。
pub fn date(at: Millis, now: Millis) -> String {
    let local = |at| {
        Some(
            Timestamp::from_millisecond(at)
                .ok()?
                .to_zoned_datetime(TimeZone::system()),
        )
    };
    let (Some(time), Some(now)) = (local(at), local(now)) else {
        return String::new();
    };
    let format = if time.year() == now.year() {
        "%m/%d %H:%M"
    } else {
        "%Y/%m/%d %H:%M"
    };
    time.strftime(format).to_string()
}

pub fn clock(duration: Millis) -> String {
    let seconds = duration.max(0) / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// メモリの量。1 GB を1024 MB とする。
pub fn memory(bytes: u64) -> String {
    let mb = bytes / (1 << 20);
    if mb >= 1024 {
        format!("{}.{} GB", mb / 1024, mb % 1024 * 10 / 1024)
    } else {
        format!("{mb} MB")
    }
}

/// ファイルと通信の量。画面と同じく、1 KB を1000バイトとする。
pub fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut units = ["KB", "MB", "GB", "TB"].into_iter();
    let mut unit = units.next().unwrap_or_default();
    // 丸めて「1000 KB」と出さないよう、丸めた後の値で判断する。
    for next in units {
        if value < 999.5 {
            break;
        }
        (value, unit) = (value / 1000.0, next);
    }
    if unit == "KB" || value >= 100.0 {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

/// 「5.2k」のような、おおよそのトークン数。
pub fn tokens(count: u64) -> String {
    let count = (count as f64 / 1000.0).max(0.1);
    if count < 9.95 {
        format!("{count:.1}k")
    } else {
        format!("{count:.0}k")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_rounded_to_a_readable_length() {
        let shown = [0, 999, 1000, 999_499, 999_500, 1_234_567, 14_400_000_000].map(size);
        assert_eq!(
            shown,
            [
                "0 B", "999 B", "1 KB", "999 KB", "1.0 MB", "1.2 MB", "14.4 GB"
            ]
        );
        assert_eq!([90, 5240, 134_200].map(tokens), ["0.1k", "5.2k", "134k"]);
    }

    #[test]
    fn control_characters_are_removed_but_lines_are_kept() {
        assert_eq!(block("a\r\n\tb\u{1b}[2J\u{9b}c"), "a\n\tb [2J c");
        assert_eq!(line("a\nb\u{7}"), "a b ");
    }
}
