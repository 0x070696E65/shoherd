//! 画面からの依頼。アプリと E2E 用のサーバーが、同じ入口を使う。

use std::path::PathBuf;

use capataz_core::{DiskView, LogSource};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::open::OpenWith;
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
    },
    Cleanup {
        plan_id: u64,
    },
    OpenDisk {
        view: DiskView,
        entry_id: String,
        with: OpenWith,
    },
    Autostart,
    SetAutostart {
        enabled: bool,
    },
    PreviewSound,
}

/// 画面が起動時に必要とする、設定以外の情報。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub version: &'static str,
    pub platform: &'static str,
    /// パスを `~` で短く表示するために使う
    pub home: Option<PathBuf>,
    pub read_only: bool,
    /// 「自動」のときに使う言語
    pub system_language: &'static str,
    pub sources: Vec<LogSource>,
}

impl Service {
    pub fn handle(&self, request: Request) -> Result<Value, Error> {
        match request {
            Request::Snapshot => json(&*self.snapshot()),
            Request::Info => json(&Info {
                version: env!("CARGO_PKG_VERSION"),
                platform: std::env::consts::OS,
                home: self.ports.home.clone(),
                read_only: self.is_read_only(),
                system_language: crate::language::supported(&self.ports.system_language),
                sources: self.log_sources(),
            }),
            Request::Settings => json(&self.settings()),
            Request::UpdateSettings { settings } => json(&self.update_settings(settings)?),
            Request::SetExcluded { ids, excluded } => json(&self.set_excluded(&ids, excluded)?),
            Request::OpenSession { id } => json(&self.open_session(&id)?),
            Request::OpenWorkspace { id, with } => json(&self.open_workspace(&id, with)?),
            Request::TerminateTargets { id } => json(&self.terminate_targets(&id)?),
            Request::Terminate { id, force } => json(&self.terminate(&id, force)?),
            Request::DiskReport { view } => json(&self.disk_report(view)),
            Request::Measure { view } => json(&self.measure(view)),
            Request::PlanCleanup { view, entry_id } => json(&self.plan_cleanup(view, &entry_id)?),
            Request::Cleanup { plan_id } => json(&self.cleanup(plan_id)?),
            Request::OpenDisk {
                view,
                entry_id,
                with,
            } => json(&self.open_disk(view, &entry_id, with)?),
            Request::Autostart => json(&self.ports.desktop.autostart()?),
            Request::SetAutostart { enabled } => json(&self.ports.desktop.set_autostart(enabled)?),
            Request::PreviewSound => json(&self.ports.desktop.play_sound()?),
        }
    }
}

fn json<T: Serialize>(value: &T) -> Result<Value, Error> {
    serde_json::to_value(value).map_err(|error| Error::Failed(error.to_string()))
}
