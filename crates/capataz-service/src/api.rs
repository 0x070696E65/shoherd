//! 画面からの依頼。アプリと E2E 用のサーバーが、同じ入口を使う。

use std::collections::HashMap;
use std::path::PathBuf;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use capataz_core::{DiskView, Harness, LogSource, MarkColor, Origin};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::open::{OpenWith, bundle_id};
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
        settings: Settings,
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
        /// 作業ディレクトリでなく、データの保存先を開く
        storage: bool,
    },
    PickLogFolder {
        harness: Harness,
    },
    Autostart,
    SetAutostart {
        enabled: bool,
    },
    PreviewSound,
    /// 効果音とアイコンを頼めるツール
    Designers,
    CreateSound {
        harness: Harness,
        request: String,
    },
    PreviewCreatedSound,
    AdoptSound,
    CreateIcon {
        harness: Harness,
        request: String,
        refine: bool,
    },
    CustomIcon,
    AdoptIcon,
}

/// 画面が起動時に必要とする、設定以外の情報。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub platform: &'static str,
    /// パスを `~` で短く表示するために使う
    pub home: Option<PathBuf>,
    pub read_only: bool,
    /// 「自動」のときに使う言語
    pub system_language: &'static str,
    pub sources: Vec<LogSource>,
    /// ツールのアイコン（`data:` の URL）。各社のロゴは配布物に含めず、入っているアプリから読む
    pub app_icons: HashMap<Origin, String>,
}

/// 一覧にアイコンで示すツール。ほかは名前を出す。
const WITH_ICON: [Origin; 5] = [
    Origin::T3Code,
    Origin::ChatGpt,
    Origin::Orca,
    Origin::Cmux,
    Origin::Antigravity,
];

impl Service {
    pub fn handle(&self, request: Request) -> Result<Value, Error> {
        match request {
            Request::Snapshot => json(&*self.snapshot()),
            Request::Info => json(&Info {
                platform: std::env::consts::OS,
                home: self.ports.home.clone(),
                read_only: self.is_read_only(),
                system_language: crate::language::supported(&self.ports.system_language),
                sources: self.log_sources(),
                app_icons: self.app_icons(),
            }),
            Request::Settings => json(&self.settings()),
            Request::UpdateSettings { settings } => json(&self.update_settings(settings)?),
            Request::SetExcluded { ids, excluded } => json(&self.set_excluded(&ids, excluded)?),
            Request::SetColor { id, color } => json(&self.set_color(&id, color)?),
            Request::OpenSession { id } => json(&self.open_session(&id)?),
            Request::OpenWorkspace { id, with } => json(&self.open_workspace(&id, with)?),
            Request::TerminateTargets { id } => json(&self.terminate_targets(&id)?),
            Request::Terminate { id, force } => json(&self.terminate(&id, force)?),
            Request::DiskReport { view } => json(&self.disk_report(view)),
            Request::Measure { view } => json(&self.measure(view)),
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
                storage,
            } => json(&self.open_disk(view, &entry_id, with, storage)?),
            Request::PickLogFolder { harness } => json(&self.pick_log_folder(harness)?),
            Request::Autostart => json(&self.ports.desktop.autostart()?),
            Request::SetAutostart { enabled } => json(&self.ports.desktop.set_autostart(enabled)?),
            Request::PreviewSound => json(&self.play_completion_sound()?),
            Request::Designers => json(&self.designers()),
            Request::CreateSound { harness, request } => {
                json(&self.create_sound(harness, &request)?)
            }
            Request::PreviewCreatedSound => json(&self.preview_created_sound()?),
            Request::AdoptSound => json(&self.adopt_sound()?),
            Request::CreateIcon {
                harness,
                request,
                refine,
            } => json(&self.create_icon(harness, &request, refine)?),
            Request::CustomIcon => json(&self.custom_icon_preview()),
            Request::AdoptIcon => json(&self.adopt_icon()?),
        }
    }

    fn app_icons(&self) -> HashMap<Origin, String> {
        let icon = |origin| {
            let png = self.ports.desktop.app_icon(bundle_id(origin)?)?;
            let url = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png));
            Some((origin, url))
        };
        WITH_ICON.into_iter().filter_map(icon).collect()
    }
}

fn json<T: Serialize>(value: &T) -> Result<Value, Error> {
    serde_json::to_value(value).map_err(|error| Error::Failed(error.to_string()))
}
