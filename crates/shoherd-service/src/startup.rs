//! ログイン時の自動起動。始めからオンにし、利用者が選んだ後は変えない。決まりは specs/Autostart.tla。

use crate::service::{Error, Service, lock};

impl Service {
    /// 初めて起動したときに、ログイン時の自動起動をオンにする。登録か保存ができなければ、次の起動で試す。
    pub fn enable_autostart_once(&self) {
        let desktop = &self.ports.desktop;
        if self.is_read_only() || lock(&self.store).is_autostart_decided() || !desktop.is_placed() {
            return;
        }
        if desktop.set_autostart(true).is_ok() {
            let _ = lock(&self.store).decide_autostart();
        }
    }

    /// 利用者が選んだ。先に残すので、残せなければ変えない。
    pub(crate) fn set_autostart(&self, enabled: bool) -> Result<(), Error> {
        lock(&self.store).decide_autostart()?;
        Ok(self.ports.desktop.set_autostart(enabled)?)
    }
}
