//! 通知、効果音、トレイの表示。文は画面と同じ翻訳から取る。

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use serde_json::Value;
use shoherd_core::{
    Alert, AlertKind, Footprint, IconDesign, Load, Look, ProcessState, Session, Snapshot, Status,
};

use crate::language::resolve;
use crate::open::bundle_id;
use crate::service::{Service, lock};
use crate::settings::{APP_ID, Settings};

/// トレイのアイコンとメニューに出す内容。
#[derive(Debug, Clone, PartialEq)]
pub struct Tray {
    /// 監視を止めている
    pub is_paused: bool,
    /// アイコンの動きの激しさ。`Calm` なら動かさない
    pub load: Load,
    /// 設計図から描くアイコン。波なら `None`
    pub icon: Option<Arc<IconDesign>>,
    pub summary: String,
    /// 監視中のうち、直近に動いたもの
    pub sessions: Vec<TraySession>,
    /// 終わったことに、まだ気づいていないセッションの数
    pub unnoticed: usize,
    /// 新しい版があるときの項目
    pub update: Option<TrayUpdate>,
    pub open: String,
    pub settings: String,
    pub quit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayUpdate {
    pub text: String,
    /// 入れ替えている途中で、押せない
    pub is_busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraySession {
    pub id: String,
    pub status: Status,
    pub is_conflict: bool,
    /// 終わったことに、まだ気づいていない
    pub is_new: bool,
    /// 長ければ途中で省いた作業名
    pub title: String,
    /// 状態の名前。絵を出せないメニューで、作業名の前に書く
    pub label: String,
}

/// トレイのメニューに並べるセッションの数と、作業名の長さの上限（文字数）
const TRAY_SESSIONS: usize = 5;
const TRAY_TITLE: usize = 30;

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
        self.mark_completed(&alerts);
        self.deliver(&alerts);
        self.refresh_tray();
    }

    fn mark_completed(&self, alerts: &[Alert]) {
        let snapshot = self.snapshot();
        let mut attention = lock(&self.attention);
        for alert in alerts.iter().filter(|one| one.kind == AlertKind::Completed) {
            let session = snapshot
                .sessions
                .iter()
                .find(|one| one.id == alert.session_id);
            if let Some(finished_at) = session.and_then(|session| session.finished_at) {
                attention.mark(&alert.session_id, finished_at, (self.ports.now)());
            }
        }
    }

    /// 見終わった印を外し、トレイを描き直す。
    ///
    /// 古い内容で描き直さないよう、同時には1つしか動かさない。描くにはメインスレッドを待つので、
    /// メインスレッドからは呼ばない。
    pub fn refresh_tray(&self) {
        let _drawing = lock(&self.drawing_tray);
        let front = self.notice_front();
        if !lock(&self.attention).is_empty() {
            let snapshot = self.snapshot();
            let look = |session: &Session| self.look(session, front.as_deref());
            let looks: HashMap<_, _> = snapshot
                .sessions
                .iter()
                .filter(|session| lock(&self.attention).is_marked(&session.id))
                .map(|session| (session.id.clone(), look(session)))
                .collect();
            let look = |session: &Session| looks.get(&session.id).copied().unwrap_or(Look::No);
            lock(&self.attention).update(&snapshot.sessions, look, (self.ports.now)());
        }
        let _ = self.ports.desktop.show_tray(&self.tray());
        self.show_language();
    }

    /// アプリのメニューを、設定の言語に合わせる。
    pub fn show_language(&self) {
        let _ = self.ports.desktop.show_language(self.language());
    }

    /// 新しく終わったものを見せる画面かメニューを開いた。
    pub fn open_attention(&self) {
        lock(&self.attention).open();
    }

    /// 画面かメニューを見終わった。見せたものの印を外す。
    pub fn close_attention(&self) {
        lock(&self.attention).close();
        self.refresh_tray();
    }

    fn look(&self, session: &Session, front: Option<&str>) -> Look {
        if front == Some(APP_ID) {
            return Look::Seen;
        }
        if self.was_seen_in_its_app(session) {
            return Look::Seen;
        }
        let app = bundle_id(session.origin);
        if app.is_some() && app == front {
            Look::Maybe
        } else {
            Look::No
        }
    }

    fn deliver(&self, alerts: &[Alert]) {
        let settings = self.settings();
        let snapshot = self.snapshot();
        let mut completed = false;
        for alert in alerts {
            completed |= alert.kind == AlertKind::Completed;
            let enabled = match alert.kind {
                AlertKind::Completed => settings.notify_completion,
                AlertKind::Question => settings.notify_waiting,
                _ => settings.notify_warnings,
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
                let place = match session.project.as_str() {
                    "" if session.has_no_project => self.message("row.noProject"),
                    "" => self.message("row.noWorkspace"),
                    project => project.to_owned(),
                };
                // 通知を出せなくても、監視は続ける。
                let _ = self
                    .ports
                    .desktop
                    .notify(&format!("{heading} | {place}"), &title);
            }
        }
        // 同時に複数が終わっても、音は1回だけ鳴らす。
        if completed && settings.completion_sound {
            let _ = self.play_completion_sound();
        }
    }

    pub fn tray(&self) -> Tray {
        let snapshot = self.snapshot();
        let settings = self.settings();
        let summary = if settings.monitoring {
            let (running, warnings) = tray_counts(&snapshot);
            self.message("tray.summary")
                .replace("{running}", &running.to_string())
                .replace("{warnings}", &warnings.to_string())
        } else {
            self.message("monitor.paused")
        };
        Tray {
            is_paused: !settings.monitoring,
            load: if settings.tray_animation {
                load(&snapshot, &settings)
            } else {
                Load::Calm
            },
            icon: self.tray_icon(),
            summary,
            sessions: self.tray_sessions(&snapshot),
            unnoticed: {
                let attention = lock(&self.attention);
                let ids = snapshot.sessions.iter().map(|session| &session.id);
                ids.filter(|id| attention.contains(id)).count()
            },
            update: self.tray_update(),
            open: self.message("tray.open"),
            settings: self.message("nav.settings"),
            quit: self.message("appMenu.quit").replace("{app}", "ShoHerd"),
        }
    }

    fn tray_update(&self) -> Option<TrayUpdate> {
        let update = self.update();
        let version = update.offer?;
        let is_busy = update.progress.is_some();
        let key = if is_busy {
            "update.installing"
        } else {
            "update.installVersion"
        };
        let text = self.message(key).replace("{version}", &version);
        Some(TrayUpdate { text, is_busy })
    }

    fn tray_sessions(&self, snapshot: &Snapshot) -> Vec<TraySession> {
        let attention = lock(&self.attention);
        let watched = snapshot.sessions.iter().filter(|session| !session.excluded);
        // 新しく終わったものを先に、その後は直近に動いた順に並べる。
        let (new, rest): (Vec<_>, Vec<_>) =
            watched.partition(|session| attention.contains(&session.id));
        new.into_iter()
            .chain(rest)
            .take(TRAY_SESSIONS)
            .map(|session| {
                let untitled = || self.message("session.untitled");
                let title = session.title.clone().unwrap_or_else(untitled);
                let mut short: String = title.chars().take(TRAY_TITLE).collect();
                if short.len() < title.len() {
                    short.push('…');
                }
                let is_conflict = !session.conflicts.is_empty();
                TraySession {
                    id: session.id.clone(),
                    status: session.status,
                    is_conflict,
                    is_new: attention.contains(&session.id),
                    title: short,
                    label: self.message(if is_conflict {
                        "status.conflict"
                    } else {
                        status_key(session.status)
                    }),
                }
            })
            .collect()
    }

    pub fn message(&self, key: &str) -> String {
        message(self.language(), key)
    }

    pub(crate) fn language(&self) -> &'static str {
        resolve(&self.settings().language, &self.ports.system_language)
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

/// 進行中のセッションがあるか、警告色の行、PC 全体に対するメモリの合計のうち、最も激しいもの。
fn load(snapshot: &Snapshot, settings: &Settings) -> Load {
    let cpu_warning = f64::from(settings.cpu_warning);
    let gpu_warning = f64::from(settings.gpu_warning);
    let memory_warning = f64::from(settings.memory_warning_mb) * f64::from(1 << 20);
    let watched = || snapshot.sessions.iter().filter(|session| !session.excluded);
    let working = if watched().any(is_in_progress) {
        Load::Working
    } else {
        Load::Calm
    };
    // 共有のプロセスの値はアプリ全体のもので、1つのセッションの基準とは比べられない。
    let own = watched().filter(|session| session.process.state != ProcessState::Shared);
    let rows = own.flat_map(|session| {
        let cpu = session.process.cpu.map(f64::from);
        let memory = session.process.memory.map(|memory| memory as f64);
        let cpu = cpu.map(|cpu| Load::over(cpu, cpu_warning));
        let gpu = Load::of_gpu(f64::from(session.process.gpu), gpu_warning);
        cpu.into_iter()
            .chain([gpu])
            .chain(memory.map(|memory| Load::over(memory, memory_warning)))
    });
    let whole = Load::of_whole(
        Footprint::of(&snapshot.sessions).memory,
        snapshot.machine.memory,
    );
    rows.fold(working.max(whole), Load::max)
}

/// 画面の「進行中」タブと同じ数え方。応答なしは、警告にだけ数える。
fn is_in_progress(session: &Session) -> bool {
    matches!(session.status, Status::Running | Status::Compacting)
}

/// 進行中と警告の件数。
fn tray_counts(snapshot: &Snapshot) -> (usize, usize) {
    let watched = snapshot.sessions.iter().filter(|session| !session.excluded);
    let (mut running, mut warnings) = (0, 0);
    for session in watched {
        running += usize::from(is_in_progress(session));
        let is_warning = matches!(
            session.status,
            Status::Stalled | Status::Orphan | Status::Interrupted
        );
        warnings += usize::from(is_warning || !session.conflicts.is_empty());
    }
    (running, warnings)
}

/// 翻訳した文。訳がなければ英語、それもなければキーをそのまま返す。
pub fn message(language: &str, key: &str) -> String {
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
                "row.noProject",
                "row.noWorkspace",
                "status.stalled",
                "status.orphan",
                "status.interrupted",
                "status.conflict",
                "status.completed",
                "status.waiting",
                "tray.summary",
                "tray.open",
                "nav.settings",
                "monitor.paused",
                "providers.homeOf",
                "providers.commandOf",
                "settings.choose",
                "context.total",
                "context.totalOf",
                "context.estimate",
                "context.about",
                "context.count",
                "context.author.user",
                "context.author.agent",
                "context.missing",
                "context.sealed",
                "context.part.summary",
                "context.part.messages",
                "context.part.remarks",
                "context.part.past-summaries",
                "appMenu.about",
                "appMenu.settings",
                "appMenu.services",
                "appMenu.hide",
                "appMenu.hideOthers",
                "appMenu.quit",
                "appMenu.file",
                "appMenu.closeWindow",
                "appMenu.edit",
                "appMenu.undo",
                "appMenu.redo",
                "appMenu.cut",
                "appMenu.copy",
                "appMenu.paste",
                "appMenu.selectAll",
                "appMenu.view",
                "appMenu.fullscreen",
                "appMenu.window",
                "appMenu.minimize",
                "appMenu.zoom",
                "appMenu.help",
            ] {
                assert_ne!(message(language, key), key, "{language}");
            }
            assert!(message(language, "tray.summary").contains("{running}"));
            assert!(message(language, "tray.summary").contains("{warnings}"));
            for key in ["appMenu.about", "appMenu.hide", "appMenu.quit"] {
                assert!(message(language, key).contains("{app}"), "{language}");
            }
        }
        assert_eq!(message("ja", "none"), "none");
    }
}
