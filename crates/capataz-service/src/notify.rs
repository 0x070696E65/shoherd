//! 通知、効果音、トレイの表示。文は画面と同じ翻訳から取る。

use std::collections::HashMap;
use std::sync::OnceLock;

use capataz_core::{Alert, AlertKind, Snapshot, Status};
use serde_json::Value;

use crate::language::resolve;
use crate::service::Service;

/// トレイのアイコンとメニューに出す内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tray {
    pub state: TrayState,
    pub summary: String,
    /// 監視中のうち、直近に動いたもの
    pub sessions: Vec<TraySession>,
    pub open: String,
    pub settings: String,
    pub quit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraySession {
    pub id: String,
    /// 状態と作業名
    pub label: String,
}

/// トレイのメニューに並べるセッションの数と、作業名の長さの上限（文字数）
const TRAY_SESSIONS: usize = 5;
const TRAY_TITLE: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Paused,
    Normal,
    Warning,
    Conflict,
}

impl Service {
    /// 定期的な1回分の監視をし、通知とトレイを更新する。
    pub fn step(&self) {
        self.observe(false);
    }

    /// 利用者の操作の結果を、次の監視を待たずに一覧へ反映する。
    pub(crate) fn reflect(&self) {
        self.observe(true);
    }

    fn observe(&self, asked: bool) {
        let alerts = self.tick(asked);
        self.deliver(&alerts);
        let _ = self.ports.desktop.show_tray(&self.tray());
    }

    fn deliver(&self, alerts: &[Alert]) {
        let settings = self.settings();
        let snapshot = self.snapshot();
        let mut completed = false;
        for alert in alerts {
            completed |= alert.kind == AlertKind::Completed;
            let is_finished = matches!(alert.kind, AlertKind::Completed | AlertKind::Question);
            let enabled = if is_finished {
                settings.notify_completion
            } else {
                settings.notify_warnings
            };
            let sessions = &snapshot.sessions;
            let session = sessions.iter().find(|one| one.id == alert.session_id);
            if let Some(session) = session.filter(|_| enabled) {
                let untitled = || self.message("session.untitled");
                let title = session.title.clone().unwrap_or_else(untitled);
                let heading = self.message(match alert.kind {
                    AlertKind::Stalled => "status.stalled",
                    AlertKind::Orphan => "status.orphan",
                    AlertKind::Interrupted => "status.interrupted",
                    AlertKind::Conflict => "status.conflict",
                    AlertKind::Completed => "status.completed",
                    AlertKind::Question => "status.waiting",
                });
                // 通知を出せなくても、監視は続ける。
                let _ = self
                    .ports
                    .desktop
                    .notify(&format!("{heading} · {}", session.project), &title);
            }
        }
        // 同時に複数が終わっても、音は1回だけ鳴らす。
        if completed && settings.completion_sound {
            let _ = self.ports.desktop.play_sound();
        }
    }

    pub fn tray(&self) -> Tray {
        let snapshot = self.snapshot();
        let (state, summary) = if self.settings().monitoring {
            let (state, active, warnings) = tray_state(&snapshot);
            let summary = self
                .message("tray.summary")
                .replace("{active}", &active.to_string())
                .replace("{warnings}", &warnings.to_string());
            (state, summary)
        } else {
            (TrayState::Paused, self.message("monitor.paused"))
        };
        Tray {
            state,
            summary,
            sessions: self.tray_sessions(&snapshot),
            open: self.message("tray.open"),
            settings: self.message("nav.settings"),
            quit: self.message("tray.quit"),
        }
    }

    fn tray_sessions(&self, snapshot: &Snapshot) -> Vec<TraySession> {
        let watched = snapshot.sessions.iter().filter(|session| !session.excluded);
        watched
            .take(TRAY_SESSIONS)
            .map(|session| {
                let status = if session.conflicts.is_empty() {
                    self.message(status_key(session.status))
                } else {
                    self.message("status.conflict")
                };
                let untitled = || self.message("session.untitled");
                let title = session.title.clone().unwrap_or_else(untitled);
                let mut short: String = title.chars().take(TRAY_TITLE).collect();
                if short.len() < title.len() {
                    short.push('…');
                }
                TraySession {
                    id: session.id.clone(),
                    label: format!("{status} · {short}"),
                }
            })
            .collect()
    }

    pub fn message(&self, key: &str) -> String {
        let language = resolve(&self.settings().language, &self.ports.system_language);
        message(language, key)
    }
}

fn status_key(status: Status) -> &'static str {
    match status {
        Status::Running => "status.running",
        Status::Compacting => "status.compacting",
        Status::Waiting => "status.waiting",
        Status::Stalled => "status.stalled",
        Status::Limited => "status.limited",
        Status::Orphan => "status.orphan",
        Status::Interrupted => "status.interrupted",
        Status::Stopped => "status.stopped",
        Status::Completed => "status.completed",
    }
}

fn tray_state(snapshot: &Snapshot) -> (TrayState, usize, usize) {
    let watched = snapshot.sessions.iter().filter(|session| !session.excluded);
    let (mut active, mut warnings, mut conflicts) = (0, 0, 0);
    for session in watched {
        active += usize::from(session.status.is_processing());
        let is_conflict = !session.conflicts.is_empty();
        conflicts += usize::from(is_conflict);
        let is_warning = matches!(
            session.status,
            Status::Stalled | Status::Orphan | Status::Interrupted
        );
        warnings += usize::from(is_warning || is_conflict);
    }
    let state = match (conflicts, warnings) {
        (1.., _) => TrayState::Conflict,
        (0, 1..) => TrayState::Warning,
        (0, 0) => TrayState::Normal,
    };
    (state, active, warnings)
}

/// 翻訳した文。訳がなければ英語、それもなければキーをそのまま返す。
fn message(language: &str, key: &str) -> String {
    static MESSAGES: OnceLock<HashMap<&str, Value>> = OnceLock::new();
    let messages = MESSAGES.get_or_init(|| {
        macro_rules! load {
            ($($code:literal),*) => {
                HashMap::from([$((
                    $code,
                    serde_json::from_str(include_str!(concat!("../../../locales/", $code, ".json")))
                        .expect("翻訳のファイルは JSON"),
                )),*])
            };
        }
        load!(
            "en", "ja", "ko", "fr", "pt", "it", "es", "zh-Hans", "zh-Hant"
        )
    });
    [language, "en"]
        .iter()
        .find_map(|code| messages.get(code)?.get(key)?.as_str())
        .unwrap_or(key)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_used_here_exist_in_every_language() {
        for language in [
            "en", "ja", "ko", "fr", "pt", "it", "es", "zh-Hans", "zh-Hant",
        ] {
            for key in [
                "session.untitled",
                "status.stalled",
                "status.orphan",
                "status.interrupted",
                "status.conflict",
                "status.completed",
                "status.waiting",
                "status.running",
                "status.compacting",
                "status.limited",
                "status.stopped",
                "tray.summary",
                "tray.open",
                "nav.settings",
                "tray.quit",
                "monitor.paused",
            ] {
                assert_ne!(message(language, key), key, "{language}");
            }
            assert!(message(language, "tray.summary").contains("{active}"));
            assert!(message(language, "tray.summary").contains("{warnings}"));
        }
        assert_eq!(message("ja", "none"), "none");
    }
}
