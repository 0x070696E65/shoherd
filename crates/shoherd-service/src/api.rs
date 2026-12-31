//! 画面からの依頼。アプリと E2E 用のサーバーが、同じ入口を使う。

use std::collections::HashMap;
use std::hash::Hash;
use std::path::PathBuf;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shoherd_core::{ActionKind, DiskView, Harness, LogSource, MarkColor, Millis, Origin};

use crate::logo::Logo;
use crate::network::{Part, Place};
use crate::open::{DiskPlace, GROK_BUILD, Link, OpenWith, bundle_id};
use crate::provider::Maker;
use crate::service::{Error, Service};
use crate::settings::Settings;

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Request {
    Snapshot,
    Info,
    Settings,
    UpdateSettings {
        settings: Box<Settings>,
    },
    SetExcluded {
        ids: Vec<String>,
        excluded: bool,
    },
    SetColor {
        id: String,
        color: Option<MarkColor>,
    },
    OpenSession {
        id: String,
    },
    OpenWorkspace {
        id: String,
        with: OpenWith,
    },
    /// 「アプリについて」のリンクを、ブラウザで開く
    OpenLink {
        link: Link,
    },
    /// 今エージェントに送られている内容。まだ読めないツールなら `null`
    Context {
        id: String,
        /// 前に読んだときの印
        seen: Option<String>,
    },
    /// 同じ内容の全文を、テキストエディタで開く
    OpenContext {
        id: String,
    },
    /// 外との通信の一覧。前に読んだときから変わっていなければ `null`
    Network {
        id: String,
        /// 前に読んだときの印
        seen: Option<String>,
        /// 1つの種類だけを出す
        kind: Option<ActionKind>,
        part: Part,
    },
    /// 1つの行で、送った内容と受け取った内容
    NetworkContents {
        id: String,
        row: Place,
    },
    /// 同じ一覧の全部を、選んだ場所のファイルに書き出す。取り消したら `false`
    ExportNetwork {
        id: String,
    },
    /// エージェントが作ったファイルとフォルダ。前に読んだときから変わっていなければ `null`
    SessionFiles {
        id: String,
        /// 前に読んだときの印
        seen: Option<String>,
    },
    /// 同じ一覧のフォルダの中の1段分
    SessionFolder {
        id: String,
        path: PathBuf,
    },
    OpenSessionFile {
        id: String,
        path: PathBuf,
        with: OpenWith,
    },
    /// ロゴを zip にまとめ、選んだ場所に保存する。取り消したら `false`
    SaveLogos {
        logos: Vec<Logo>,
    },
    TerminateTargets {
        id: String,
    },
    Terminate {
        id: String,
        force: bool,
    },
    DiskReport {
        view: DiskView,
    },
    Measure {
        view: DiskView,
    },
    /// エージェントが作ったフォルダの中の1段分
    DiskFolder {
        entry_id: String,
        /// 行のフォルダからの場所。空なら直下
        part: String,
    },
    PlanCleanup {
        view: DiskView,
        entry_id: String,
        /// 会話履歴の行のうち、移す会話の名前。なければ行の全体
        part: Option<String>,
    },
    /// 一覧のセッション1件の会話を移す準備。移すのは `Cleanup`
    PlanConversation {
        id: String,
    },
    Cleanup {
        plan_id: u64,
    },
    OpenDisk {
        view: DiskView,
        entry_id: String,
        with: OpenWith,
        place: DiskPlace,
    },
    /// 各ツールの版、ログインしているか、使えるモデル
    Providers,
    /// 監視できるアプリのうち、入っているもの
    InstalledApps,
    /// ブラウザでログインが終わるまで待つ
    Login {
        harness: Harness,
        home: Option<PathBuf>,
    },
    EnterLoginCode {
        harness: Harness,
        home: Option<PathBuf>,
        code: String,
    },
    CancelLogin {
        harness: Harness,
    },
    Logout {
        harness: Harness,
        home: Option<PathBuf>,
    },
    /// ShoHerd を MCP のサーバーとして登録してあるツール
    McpTools {
        project: Option<PathBuf>,
    },
    /// 登録先に選べる、最近使ったプロジェクト
    McpProjects,
    PickMcpProject,
    /// そのとおりになったかを返す
    RegisterMcp {
        harness: Harness,
        project: Option<PathBuf>,
        registered: bool,
    },
    /// 登録か解除のコマンドを、ターミナルで動かす
    RunMcpCommand {
        harness: Harness,
        project: Option<PathBuf>,
    },
    OpenMcpConfig {
        harness: Harness,
        project: Option<PathBuf>,
    },
    PickLogFolder {
        harness: Harness,
    },
    PickCommand {
        harness: Harness,
    },
    Autostart,
    SetAutostart {
        enabled: bool,
    },
    PreviewSound,
    CreateSound {
        maker: Maker,
        request: String,
    },
    PreviewCreatedSound,
    AdoptSound,
    CreateIcon {
        maker: Maker,
        request: String,
        refine: bool,
    },
    IconPreviews,
    AdoptIcon,
    /// アプリの版と、見つけた新しい版
    Update,
    CheckUpdate,
    /// 入れ替えて開き直す
    InstallUpdate,
}

/// 画面が起動時に必要とする、設定以外の情報。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub platform: &'static str,
    /// パスを `~` で短く表示するために使う
    pub home: Option<PathBuf>,
    pub read_only: bool,
    /// 起動した時刻。起動し直したかを見分けるのに使う
    pub launched_at: Millis,
    /// 「自動」のときに使う言語
    pub system_language: &'static str,
    pub sources: Vec<LogSource>,
    /// ツールのアイコン（`data:` の URL）。各社のロゴは配布物に含めず、入っているアプリから読む。
    /// 借りるアプリがない OpenCode だけは、公式のロゴを使う（docs/DESIGN.md）
    pub app_icons: HashMap<Origin, String>,
    /// 設定の「プロバイダー」に出すアイコン
    pub tool_icons: HashMap<Harness, String>,
}

/// アイコンで示すアプリ。ほかは名前を出す。
const WITH_ICON: [Origin; 5] = [
    Origin::T3Code,
    Origin::ChatGpt,
    Origin::Orca,
    Origin::Cmux,
    Origin::Antigravity,
];

/// 各ツールの、アイコンを借りるアプリ。
const TOOL_APPS: [(Harness, Option<&str>); 4] = [
    (Harness::ClaudeCode, Some("com.anthropic.claudefordesktop")),
    (Harness::Codex, bundle_id(Origin::ChatGpt)),
    (Harness::Agy, bundle_id(Origin::Antigravity)),
    (Harness::Grok, Some(GROK_BUILD)),
];

const OPENCODE_ICON: &str = include_str!("icons/opencode.svg");

impl Service {
    pub fn handle(&self, request: Request) -> Result<Value, Error> {
        match request {
            Request::Snapshot => json(&*self.snapshot()),
            Request::Info => json(&Info {
                platform: std::env::consts::OS,
                home: self.ports.home.clone(),
                read_only: self.is_read_only(),
                launched_at: self.launched_at,
                system_language: crate::language::supported(&self.ports.system_language),
                sources: self.log_sources(),
                app_icons: self.icons(WITH_ICON.map(|origin| (origin, bundle_id(origin)))),
                tool_icons: self.tool_icons(),
            }),
            Request::Settings => json(&self.settings()),
            Request::UpdateSettings { settings } => json(&self.update_settings(*settings)?),
            Request::SetExcluded { ids, excluded } => json(&self.set_excluded(&ids, excluded)?),
            Request::SetColor { id, color } => json(&self.set_color(&id, color)?),
            Request::OpenSession { id } => json(&self.open_session(&id)?),
            Request::OpenWorkspace { id, with } => json(&self.open_workspace(&id, with)?),
            Request::OpenLink { link } => json(&self.open_link(link)?),
            Request::Context { id, seen } => json(&self.context(&id, seen.as_deref())?),
            Request::OpenContext { id } => json(&self.open_context(&id)?),
            Request::Network {
                id,
                seen,
                kind,
                part,
            } => json(&self.network(&id, seen.as_deref(), kind, &part)?),
            Request::NetworkContents { id, row } => json(&self.network_contents(&id, &row)?),
            Request::ExportNetwork { id } => json(&self.export_network(&id)?),
            Request::SessionFiles { id, seen } => json(&self.session_files(&id, seen.as_deref())?),
            Request::SessionFolder { id, path } => json(&self.session_folder(&id, &path)?),
            Request::OpenSessionFile { id, path, with } => {
                json(&self.open_session_file(&id, &path, with)?)
            }
            Request::SaveLogos { logos } => json(&self.save_logos(&logos)?),
            Request::TerminateTargets { id } => json(&self.terminate_targets(&id)?),
            Request::Terminate { id, force } => json(&self.terminate(&id, force)?),
            Request::DiskReport { view } => json(&self.disk_report(view)),
            Request::Measure { view } => json(&self.measure(view)),
            Request::DiskFolder { entry_id, part } => json(&self.disk_folder(&entry_id, &part)?),
            Request::PlanCleanup {
                view,
                entry_id,
                part,
            } => json(&self.plan_cleanup(view, &entry_id, part.as_deref())?),
            Request::PlanConversation { id } => json(&self.plan_conversation(&id)?),
            Request::Cleanup { plan_id } => json(&self.cleanup(plan_id)?),
            Request::OpenDisk {
                view,
                entry_id,
                with,
                place,
            } => json(&self.open_disk(view, &entry_id, with, &place)?),
            Request::Providers => json(&self.providers()),
            Request::InstalledApps => json(&self.installed_apps()),
            Request::Login { harness, home } => json(&self.login(harness, home.as_deref())?),
            Request::EnterLoginCode {
                harness,
                home,
                code,
            } => json(&self.enter_login_code(harness, home.as_deref(), &code)?),
            Request::CancelLogin { harness } => json(&self.cancel_login(harness)),
            Request::Logout { harness, home } => json(&self.logout(harness, home.as_deref())?),
            Request::McpTools { project } => json(&self.mcp_tools(project.as_deref())?),
            Request::McpProjects => json(&self.mcp_projects()),
            Request::PickMcpProject => json(&self.pick_mcp_project()?),
            Request::RegisterMcp {
                harness,
                project,
                registered,
            } => json(&self.register_mcp(harness, project.as_deref(), registered)?),
            Request::RunMcpCommand { harness, project } => {
                json(&self.run_mcp_command(harness, project.as_deref())?)
            }
            Request::OpenMcpConfig { harness, project } => {
                json(&self.open_mcp_config(harness, project.as_deref())?)
            }
            Request::PickLogFolder { harness } => json(&self.pick_log_folder(harness)?),
            Request::PickCommand { harness } => json(&self.pick_command(harness)?),
            Request::Autostart => json(&self.ports.desktop.autostart()?),
            Request::SetAutostart { enabled } => json(&self.set_autostart(enabled)?),
            Request::PreviewSound => json(&self.play_completion_sound()?),
            Request::CreateSound { maker, request } => json(&self.create_sound(&maker, &request)?),
            Request::PreviewCreatedSound => json(&self.preview_created_sound()?),
            Request::AdoptSound => json(&self.adopt_sound()?),
            Request::CreateIcon {
                maker,
                request,
                refine,
            } => json(&self.create_icon(&maker, &request, refine)?),
            Request::IconPreviews => json(&self.icon_previews()),
            Request::AdoptIcon => json(&self.adopt_icon()?),
            Request::Update => json(&self.update()),
            Request::CheckUpdate => json(&self.check_update()?),
            Request::InstallUpdate => json(&self.install_update()?),
        }
    }

    fn tool_icons(&self) -> HashMap<Harness, String> {
        let mut icons = self.icons(TOOL_APPS);
        icons.insert(Harness::OpenCode, data_url("svg+xml", OPENCODE_ICON));
        icons
    }

    fn icons<K: Eq + Hash, const N: usize>(
        &self,
        apps: [(K, Option<&str>); N],
    ) -> HashMap<K, String> {
        let icon = |(key, app): (K, Option<&str>)| Some((key, self.icon(app?)?));
        apps.into_iter().filter_map(icon).collect()
    }

    /// `data:` の URL にしたアイコン。アプリがなければ `None`
    pub(crate) fn icon(&self, bundle_id: &str) -> Option<String> {
        let png = self.ports.desktop.app_icon(bundle_id)?;
        Some(data_url("png", png))
    }
}

fn data_url(kind: &str, image: impl AsRef<[u8]>) -> String {
    format!("data:image/{kind};base64,{}", BASE64_STANDARD.encode(image))
}

fn json<T: Serialize>(value: &T) -> Result<Value, Error> {
    serde_json::to_value(value).map_err(|error| Error::Failed(error.to_string()))
}
