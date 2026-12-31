//! アプリ自身の更新。配布元と公開鍵は tauri.conf.json の `plugins.updater`、決まりは
//! `shoherd-service` の `update.rs` に書く。

use std::io::ErrorKind;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::json;
use shoherd_service::{Error, Offer, Service, Updater};
use tauri::async_runtime::block_on;
use tauri::utils::platform::bundle_type;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Error as UpdateError, Update, UpdaterExt};

use crate::{App, show, window};

/// 返事がないときに、あきらめるまでの時間。遅い回線でもダウンロードは続けられるよう、全体の上限はない。
const CONNECT: Duration = Duration::from_secs(15);
const READ: Duration = Duration::from_secs(30);

pub struct SystemUpdater(pub AppHandle);

impl Updater for SystemUpdater {
    fn version(&self) -> String {
        self.0.package_info().version.to_string()
    }

    fn is_supported(&self) -> bool {
        !tauri::is_dev() && bundle_type().is_some()
    }

    fn check(&self) -> Result<Option<Arc<dyn Offer>>, Error> {
        let updater = self
            .0
            .updater_builder()
            .configure_client(|client| client.connect_timeout(CONNECT).read_timeout(READ))
            .build();
        let found = updater.and_then(|updater| block_on(updater.check()));
        let found = found.map_err(describe)?;
        Ok(found.map(|update| Arc::new(SystemOffer(update)) as Arc<dyn Offer>))
    }

    fn restart(&self) {
        self.0.request_restart();
    }
}

struct SystemOffer(Update);

impl Offer for SystemOffer {
    fn version(&self) -> &str {
        &self.0.version
    }

    fn install(&self, progress: &dyn Fn(u8)) -> Result<(), Error> {
        let mut received = 0;
        let on_chunk = |length: usize, total: Option<u64>| {
            received += length as u64;
            // 大きさが分からなければ、0% のままにする。
            if let Some(percent) = (received * 100).checked_div(total.unwrap_or(0)) {
                progress(percent.min(100) as u8);
            }
        };
        // 作者の署名も、ここで確かめる。
        let archive = block_on(self.0.download(on_chunk, || ())).map_err(describe)?;
        #[cfg(target_os = "linux")]
        return crate::linux::install(&archive);
        #[cfg(not(target_os = "linux"))]
        self.0.install(archive).map_err(describe)
    }
}

/// ディスクイメージや、隔離されたアプリの仮の置き場所は書き換えられない。
fn describe(error: UpdateError) -> Error {
    match error {
        UpdateError::TempDirNotOnSameMountPoint => Error::Misplaced,
        UpdateError::Io(error) if error.kind() == ErrorKind::ReadOnlyFilesystem => Error::Misplaced,
        error => Error::Failed(error.to_string()),
    }
}

/// 時期が来ていれば、監視を待たせずに調べる。調べられなくても、次の時期まで何も言わない。
pub fn check_if_due(service: &Arc<Service>) {
    if service.is_update_check_due() {
        let service = service.clone();
        thread::spawn(move || service.check_update());
    }
}

/// メニューから頼まれた更新。できなければ画面を出し、理由を React に出させる。
pub fn install(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        let result = app.state::<App>().service.install_update();
        if let Err(error) = result {
            show(&app);
            window::tell(&app, "update-failed", &json!(error));
        }
    });
}
