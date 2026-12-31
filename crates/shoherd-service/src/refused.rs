//! 画面のない所で `Service` に渡す、いつも断る部品。

use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use shoherd_adapters::{Moment, Resolver, TrafficSource};
use shoherd_core::{Harness, Origin};

use crate::agent::{Agent, Answer, AskError, Choice, Tool};
use crate::inspect::Inspection;
use crate::login::LoginRun;
use crate::mcp_order::Order;
use crate::notify::Tray;
use crate::service::{Desktop, Error, PathPrompt};
use crate::terminate::Signals;
use crate::trash::Trash;
use crate::update::{Offer, Updater};

pub struct Refused;

fn refused<T>() -> io::Result<T> {
    Err(io::Error::from(io::ErrorKind::PermissionDenied))
}

impl Trash for Refused {
    fn trash(&self, _: &Path) -> io::Result<()> {
        refused()
    }
}

impl Signals for Refused {
    fn send(&self, _: u32, _: bool) -> io::Result<()> {
        refused()
    }
}

impl Agent for Refused {
    fn find(&self, _: Harness) -> Option<PathBuf> {
        None
    }

    fn inspect(&self, _: &Tool, _: bool) -> Option<Inspection> {
        None
    }

    fn ask(&self, _: &Tool, _: &Choice, _: &str, _: &Value) -> Result<Answer, AskError> {
        Err(AskError::Failed)
    }

    fn login(&self, _: &Tool) -> Option<Box<dyn LoginRun>> {
        None
    }

    fn logout(&self, _: &Tool) -> bool {
        false
    }

    fn register(&self, _: &Order) -> bool {
        false
    }

    fn forget(&self, _: &Tool, _: &str) -> bool {
        false
    }
}

impl Updater for Refused {
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").into()
    }

    fn is_supported(&self) -> bool {
        false
    }

    fn check(&self) -> Result<Option<Arc<dyn Offer>>, Error> {
        Ok(None)
    }

    fn restart(&self) {}
}

impl TrafficSource for Refused {
    fn start(&self) -> bool {
        false
    }

    fn stop(&self) {}

    fn take(&self) -> Vec<Moment> {
        Vec::new()
    }
}

/// 名前は、アプリが調べて保存したものだけを使う。
impl Resolver for Refused {
    fn addresses(&self, _: &str) -> Vec<IpAddr> {
        Vec::new()
    }

    fn name(&self, _: IpAddr) -> Option<String> {
        None
    }
}

impl Desktop for Refused {
    fn autostart(&self) -> io::Result<bool> {
        refused()
    }

    fn set_autostart(&self, _: bool) -> io::Result<()> {
        refused()
    }

    fn is_placed(&self) -> bool {
        false
    }

    fn program(&self) -> Option<PathBuf> {
        None
    }

    fn play_sound(&self, _: Option<&Path>) -> io::Result<()> {
        refused()
    }

    fn notify(&self, _: &str, _: &str) -> io::Result<()> {
        refused()
    }

    fn show_tray(&self, _: &Tray) -> io::Result<()> {
        refused()
    }

    fn show_language(&self, _: &str) -> io::Result<()> {
        refused()
    }

    fn pick_path(&self, _: &PathPrompt) -> io::Result<Option<PathBuf>> {
        refused()
    }

    fn pick_save(&self, _: &str) -> io::Result<Option<PathBuf>> {
        refused()
    }

    fn frontmost_app(&self) -> Option<String> {
        None
    }

    fn app_icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn has_app(&self, _: Origin) -> bool {
        false
    }
}
