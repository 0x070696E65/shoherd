//! 表示する文。言語も訳も、アプリと同じものを使う。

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
