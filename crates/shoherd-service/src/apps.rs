//! 監視できるアプリが、この PC に入っているか。

use std::collections::HashMap;
use std::path::Path;

use shoherd_core::Origin;

use crate::open::bundle_id;
use crate::service::Service;

const WATCHED: [Origin; 6] = [
    Origin::ChatGpt,
    Origin::Antigravity,
    Origin::T3Code,
    Origin::Orca,
    Origin::Cmux,
    Origin::Herdr,
];

impl Service {
    /// 入っているアプリと、そのアイコン。コマンドで動く Herdr にはアイコンがない。
    pub(crate) fn installed_apps(&self) -> HashMap<Origin, Option<String>> {
        WATCHED
            .into_iter()
            .filter(|app| self.ports.desktop.has_app(*app))
            .map(|app| (app, bundle_id(app).and_then(|id| self.icon(id))))
            .collect()
    }
}

/// アプリを使うと作られるフォルダがあるか。
///
/// Linux の AppImage は好きな場所に置けるので、アプリそのものを探しても見つからないことがある。
pub fn has_data(app: Origin, home: &Path) -> bool {
    let folder = match app {
        Origin::ChatGpt => ".config/Codex",
        Origin::Antigravity => ".config/Antigravity",
        Origin::Orca => ".config/orca",
        Origin::T3Code => ".t3",
        _ => return false,
    };
    home.join(folder).is_dir()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn an_app_is_known_by_the_folder_it_makes() {
        let home = tempfile::tempdir().unwrap();
        let has = |app| has_data(app, home.path());
        assert!(!has(Origin::Orca));
        // 同じ名前でも、画面の読み上げソフトの Orca は別の場所を使う。
        fs::create_dir_all(home.path().join(".local/share/orca")).unwrap();
        assert!(!has(Origin::Orca));
        fs::create_dir_all(home.path().join(".config/orca")).unwrap();
        assert!(has(Origin::Orca));
        assert!(!has(Origin::T3Code));
        assert!(!has(Origin::Cmux));
    }
}
