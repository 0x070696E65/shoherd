//! 定期監視、設定の保存、操作。CLI とデスクトップアプリが使う。

mod agent;
pub mod api;
pub mod codex_cli;
mod design;
mod disk;
mod expand;
mod herdr;
pub mod icon;
pub mod language;
pub mod monitor;
pub mod notify;
pub mod open;
pub mod processes;
mod resume;
mod row;
pub mod service;
pub mod settings;
pub mod sound;
pub mod terminate;
pub mod trash;
mod unread;

pub use agent::{Agent, AskError, SystemAgent};
pub use api::{Info, Request};
pub use design::DesignError;
pub use monitor::Monitor;
pub use notify::{Tray, TraySession, TrayState};
pub use open::{Destination, DiskPlace, OpenWith, Opener, SystemOpener};
pub use service::{Desktop, Error, FolderPrompt, Ports, Service};
pub use settings::{Settings, Store, config_dir, write_json};
pub use terminate::{Signals, SystemSignals, Target, TerminateResult};
pub use trash::{SystemTrash, Trash};
