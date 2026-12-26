//! 定期監視、設定の保存、操作。CLI とデスクトップアプリが使う。

mod acp;
mod agent;
pub mod api;
pub mod codex_cli;
mod command;
mod design;
mod disk;
mod herdr;
pub mod icon;
mod inspect;
pub mod language;
pub mod monitor;
pub mod notify;
pub mod open;
pub mod processes;
mod provider;
mod resume;
mod row;
pub mod service;
pub mod settings;
pub mod sound;
pub mod terminate;
pub mod trash;
mod unread;

pub use agent::{Agent, Answer, AskError, Choice, Effort, SystemAgent, Tool};
pub use api::{Info, Request};
pub use design::DesignError;
pub use inspect::{Inspection, Model};
pub use monitor::Monitor;
pub use notify::{Tray, TraySession, TrayState};
pub use open::{Destination, DiskPlace, OpenWith, Opener, SystemOpener};
pub use provider::{Maker, Provider};
pub use service::{Desktop, Error, PathPrompt, Ports, Service};
pub use settings::{Settings, Store, config_dir, write_json};
pub use terminate::{Signals, SystemSignals, Target, TerminateResult};
pub use trash::{SystemTrash, Trash};
