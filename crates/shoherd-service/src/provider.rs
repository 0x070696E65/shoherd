//! 設定の「プロバイダー」に出す、各ツールの状態。

use std::path::{Path, PathBuf};
use std::thread;

use serde::{Deserialize, Serialize};
use shoherd_adapters::is_signed_in_to_opencode;
use shoherd_core::Harness;

use crate::agent::{Effort, Tool};
use crate::command::unusual;
use crate::inspect::Model;
use crate::service::{Error, PathPrompt, Service};

/// 効果音やアイコンを頼む相手。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Maker {
    pub harness: Harness,
    /// 別のアカウントの場所。`None` なら、ふだん使うもの
    pub home: Option<PathBuf>,
    /// モデルの ID。`None` なら、ツールの標準のもの
    pub model: Option<String>,
    pub effort: Option<Effort>,
}

impl Default for Maker {
    fn default() -> Self {
        Self {
            harness: Harness::ClaudeCode,
            home: None,
            model: None,
            effort: None,
        }
    }
}

/// ツールと、その1つのアカウント。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub harness: Harness,
    /// 利用者が加えた、別のアカウントの場所。ふだん使うものなら `None`
    pub home: Option<PathBuf>,
    /// データを置いている場所
    pub path: PathBuf,
    /// `path` があるか
    pub exists: bool,
    /// 設定で決めていないときに使うコマンド
    pub found_command: Option<PathBuf>,
    /// 使うコマンドがあるか
    pub installed: bool,
    pub version: Option<String>,
    /// 分からなければ `None`
    pub signed_in: Option<bool>,
    /// 効果音やアイコンを頼めるか
    pub can_create: bool,
    pub models: Vec<Model>,
}

pub(crate) const ALL: [Harness; 5] = [
    Harness::ClaudeCode,
    Harness::Codex,
    Harness::Agy,
    Harness::Grok,
    Harness::OpenCode,
];

/// `path` に、そのツールが作るものがあるか。
pub(crate) fn is_used(harness: Harness, path: &Path) -> bool {
    let made: &[&str] = match harness {
        Harness::ClaudeCode => &[".claude.json", "projects"],
        // ログインの情報をキーチェーンに置く設定では、`auth.json` ができない。
        Harness::Codex => &["auth.json", "auth.json.lock", "config.toml", "sessions"],
        Harness::Agy | Harness::Grok | Harness::OpenCode => return true,
    };
    made.iter().any(|name| path.join(name).exists())
}

/// 効果音やアイコンを頼めるか。Grok と OpenCode には、道具を使わせず履歴も残さない呼び方がない。
fn can_create(harness: Harness) -> bool {
    !matches!(harness, Harness::Grok | Harness::OpenCode)
}

impl Service {
    /// すべてのツールを、同時に調べる。
    pub fn providers(&self) -> Vec<Provider> {
        let homes = self.homes();
        let places = ALL.iter().flat_map(|harness| {
            let of = homes.of(*harness).enumerate();
            of.map(|(index, path)| (*harness, (index > 0).then_some(path), path))
        });
        thread::scope(|scope| {
            let all: Vec<_> = places
                .map(|(harness, other, path)| {
                    scope.spawn(move || self.provider(harness, other, path))
                })
                .collect();
            all.into_iter().filter_map(|one| one.join().ok()).collect()
        })
    }

    fn provider(&self, harness: Harness, other: Option<&Path>, path: &Path) -> Provider {
        let exists = path.is_dir();
        let tool = self.tool(harness, path);
        // 使われていない場所で動かすと、ツールがそこに設定のファイルを作ってしまう。
        let is_ready = tool.home.is_none() || is_used(harness, path);
        let found = self.ports.agent.inspect(&tool, is_ready);
        Provider {
            harness,
            home: other.map(Path::to_owned),
            path: path.to_owned(),
            exists,
            found_command: self.ports.agent.find(harness),
            installed: found.is_some(),
            version: found.as_ref().and_then(|found| found.version.clone()),
            signed_in: found.as_ref().and_then(|found| match harness {
                Harness::OpenCode => is_signed_in_to_opencode(path),
                _ => found.signed_in,
            }),
            can_create: can_create(harness),
            models: found.map(|found| found.models).unwrap_or_default(),
        }
    }

    pub(crate) fn tool(&self, harness: Harness, path: &Path) -> Tool {
        Tool {
            harness,
            command: self.settings().command(harness).map(Path::to_owned),
            home: unusual(harness, path, self.ports.home.as_deref()),
        }
    }

    /// `maker` のツール。設定にない場所や、頼めないツールなら `None`
    pub(crate) fn tool_of(&self, maker: &Maker) -> Option<Tool> {
        // ID は引数として渡すので、別の引数に見えるものを通さない。
        let is_plain = maker
            .model
            .as_deref()
            .is_none_or(|model| model.starts_with(|first: char| first.is_ascii_alphanumeric()));
        (can_create(maker.harness) && is_plain)
            .then(|| self.account(maker.harness, maker.home.as_deref()))?
    }

    /// `other` は、別のアカウントの場所。設定になければ `None`
    pub(crate) fn account(&self, harness: Harness, other: Option<&Path>) -> Option<Tool> {
        let homes = self.homes();
        let path = match other {
            Some(other) => homes.of(harness).find(|path| *path == other)?,
            None => homes.main(harness),
        };
        Some(self.tool(harness, path))
    }

    /// ツールのコマンドを、利用者に選ばせる。選んだだけでは、設定は変えない。
    pub fn pick_command(&self, harness: Harness) -> Result<Option<PathBuf>, Error> {
        let settings = self.settings();
        let current = settings.command(harness).and_then(Path::parent);
        let usual = self.ports.home.as_ref().map(|home| home.join(".local/bin"));
        let start = [current.map(Path::to_owned), usual, self.ports.home.clone()];
        let message = self.message("providers.commandOf");
        Ok(self.ports.desktop.pick_path(&PathPrompt {
            message: message.replace("{tool}", harness.label()),
            choose: self.message("settings.choose"),
            start: (start.into_iter().flatten().find(|path| path.is_dir())).unwrap_or_default(),
            files: true,
        })?)
    }
}
