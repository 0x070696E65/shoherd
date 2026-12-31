//! 通知、効果音、トレイ、ログイン時の起動。

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(target_os = "macos")]
use std::sync::Arc;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use shoherd_core::{IconArt, IconDesign, Load, Origin, Status, painted, sheep};
use shoherd_service::{Desktop, PathPrompt, Tray, TraySession, TrayUpdate};
use tauri::image::Image;
use tauri::menu::{IconMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::utils::platform::bundle_type;
use tauri::{AppHandle, Manager, Wry, include_image};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;

use crate::motion::Show;

pub struct SystemDesktop {
    app: AppHandle,
    tray: Option<TrayMenu>,
    #[cfg(target_os = "macos")]
    frontmost: Arc<Mutex<Option<String>>>,
}

struct SessionItem {
    session: TraySession,
    item: IconMenuItem<Wry>,
}

struct TrayMenu {
    app: AppHandle,
    icon: TrayIcon,
    menu: Menu<Wry>,
    summary: MenuItem<Wry>,
    /// 件数の下に並ぶセッション
    sessions: Mutex<Vec<SessionItem>>,
    #[cfg(target_os = "macos")]
    shown_items: Arc<Mutex<crate::menu_icons::Shown>>,
    /// 新しい版があるときだけ、「開く」の上に出す
    update: Mutex<Option<MenuItem<Wry>>>,
    open: MenuItem<Wry>,
    settings: MenuItem<Wry>,
    quit: MenuItem<Wry>,
    /// 今出している内容。変わったときだけ書き換える
    shown: Mutex<Option<Tray>>,
}

impl SystemDesktop {
    pub fn new(app: &AppHandle, has_tray: bool) -> tauri::Result<Self> {
        #[cfg(target_os = "macos")]
        if crate::notification::is_available() {
            crate::notification::request_permission();
        }
        Ok(Self {
            app: app.clone(),
            tray: has_tray.then(|| TrayMenu::new(app)).transpose()?,
            #[cfg(target_os = "macos")]
            frontmost: {
                let app = app.clone();
                crate::menu_icons::watch_frontmost(move || crate::front_changed(&app))
            },
        })
    }

    /// 書き出したファイルの、初めの置き場所。
    fn downloads(&self) -> PathBuf {
        let path = self.app.path();
        let found = path.download_dir().or_else(|_| path.home_dir());
        found.unwrap_or_default()
    }
}

impl TrayMenu {
    fn new(app: &AppHandle) -> tauri::Result<Self> {
        let summary = MenuItem::new(app, "ShoHerd", false, None::<&str>)?;
        let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
        let settings = MenuItem::with_id(app, "settings", "Settings", true, Some("CmdOrCtrl+,"))?;
        let quit = MenuItem::with_id(app, "quit", "Quit", true, Some("CmdOrCtrl+Q"))?;
        let line = || PredefinedMenuItem::separator(app);
        let menu = Menu::with_items(
            app,
            &[&summary, &line()?, &open, &settings, &line()?, &quit],
        )?;
        #[cfg(target_os = "macos")]
        let icon = TrayIconBuilder::new();
        #[cfg(target_os = "linux")]
        let icon = TrayIconBuilder::with_id(crate::tray_motion::ID);
        let icon = icon
            .icon_templated(still(Some(&sheep()), false))
            .menu(&menu)
            .build(app)?;
        #[cfg(target_os = "macos")]
        let shown_items = {
            let shown = Arc::default();
            let (opened, closed) = (app.clone(), app.clone());
            crate::menu_icons::start(
                Arc::clone(&shown),
                move || crate::attention(&opened, true),
                move || crate::attention(&closed, false),
            );
            shown
        };
        Ok(Self {
            app: app.clone(),
            icon,
            menu,
            summary,
            sessions: Mutex::default(),
            #[cfg(target_os = "macos")]
            shown_items,
            update: Mutex::default(),
            open,
            settings,
            quit,
            shown: Mutex::default(),
        })
    }

    fn show(&self, tray: &Tray) -> tauri::Result<()> {
        self.summary.set_text(&tray.summary)?;
        self.show_sessions(&tray.sessions)?;
        self.show_update(tray.update.as_ref(), tray.sessions.len())?;
        #[cfg(target_os = "macos")]
        {
            let running =
                tray.sessions.iter().enumerate().filter(|(_, session)| {
                    session.status == Status::Running && !session.is_conflict
                });
            let spinning = running
                .map(|(index, session)| (FIRST_SESSION + index, session.title.clone()))
                .collect();
            let mut shown = self
                .shown_items
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            shown.summary.clone_from(&tray.summary);
            shown.spinning = spinning;
        }
        self.open.set_text(&tray.open)?;
        self.settings.set_text(&tray.settings)?;
        self.quit.set_text(&tray.quit)?;
        let image = still(tray.icon.as_deref(), tray.is_paused);
        #[cfg(target_os = "macos")]
        self.icon.set_icon_templated(Some(image))?;
        self.show_count(tray.unnoticed)?;
        let is_moving = !tray.is_paused && tray.load != Load::Calm;
        let show = is_moving.then(|| Show {
            load: tray.load,
            icon: tray.icon.clone(),
        });
        #[cfg(target_os = "macos")]
        self.icon.with_inner_tray_icon(move |icon| {
            if let Some(item) = icon.ns_status_item() {
                crate::tray_overlay::show(&item, show);
            }
        })?;
        #[cfg(target_os = "linux")]
        {
            let icon = self.icon.clone();
            self.app
                .run_on_main_thread(move || crate::tray_motion::show(&icon, image, show))?;
        }
        self.icon.set_tooltip(Some(&tray.summary))
    }

    #[cfg(target_os = "macos")]
    fn show_count(&self, count: usize) -> tauri::Result<()> {
        self.icon.with_inner_tray_icon(move |icon| {
            if let Some(item) = icon.ns_status_item() {
                crate::menu_icons::show_count(&item, count);
            }
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn show_count(&self, count: usize) -> tauri::Result<()> {
        self.icon
            .set_title((count > 0).then(|| format!("● {count}")))
    }

    /// `sessions` は、上に並んでいるセッションの数。
    fn show_update(&self, update: Option<&TrayUpdate>, sessions: usize) -> tauri::Result<()> {
        let mut shown = self
            .update
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(update) = update else {
            return match shown.take() {
                Some(item) => self.menu.remove(&item),
                None => Ok(()),
            };
        };
        if let Some(item) = &*shown {
            item.set_text(&update.text)?;
            return item.set_enabled(!update.is_busy);
        }
        let item = MenuItem::with_id(
            &self.app,
            "update",
            &update.text,
            !update.is_busy,
            None::<&str>,
        )?;
        // セッションの下には区切り線がある。
        self.menu.insert(&item, FIRST_SESSION + sessions + 1)?;
        *shown = Some(item);
        Ok(())
    }

    fn show_sessions(&self, sessions: &[TraySession]) -> tauri::Result<()> {
        let mut items = self
            .sessions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let shown = items.iter().map(|shown| &shown.session.id);
        if shown.eq(sessions.iter().map(|session| &session.id)) {
            for (shown, session) in items.iter_mut().zip(sessions) {
                shown.item.set_text(item_text(session))?;
                if status_key(&shown.session) != status_key(session) {
                    shown.item.set_icon(Some(status_icon(session)))?;
                }
                shown.session = session.clone();
            }
            return Ok(());
        }
        for shown in items.drain(..) {
            self.menu.remove(&shown.item)?;
        }
        for (index, session) in sessions.iter().enumerate() {
            let id = format!("{SESSION_ITEM}{}", session.id);
            let icon = Some(status_icon(session));
            let text = item_text(session);
            let item = IconMenuItem::with_id(&self.app, id, text, true, icon, None::<&str>)?;
            self.menu.insert(&item, FIRST_SESSION + index)?;
            items.push(SessionItem {
                session: session.clone(),
                item,
            });
        }
        Ok(())
    }
}

/// メニューの項目の ID のうち、セッションを表すもの。後ろにセッションの ID が続く。
pub const SESSION_ITEM: &str = "session:";

/// メニューでの、最初のセッションの位置。上には件数がある。
const FIRST_SESSION: usize = 1;

/// GNOME のメニューには絵が出ないので、Linux では状態を言葉で書く。
fn item_text(session: &TraySession) -> String {
    let title = &session.title;
    let text = if cfg!(target_os = "macos") {
        title.clone()
    } else {
        let mark = if session.is_new { "● " } else { "" };
        format!("{mark}{} | {title}", session.label)
    };
    // 1つだけの `&` は、メニューでは記号として扱われて消える。
    text.replace('&', "&&")
}

fn status_key(session: &TraySession) -> (Status, bool, bool) {
    (session.status, session.is_conflict, session.is_new)
}

/// 一覧と同じ絵。`scripts/tray-status-icons.ts` で作る。
fn status_icon(session: &TraySession) -> Image<'static> {
    if session.is_conflict {
        return include_image!("icons/status/conflict.png");
    }
    match session.status {
        Status::Running => include_image!("icons/status/running.png"),
        Status::Compacting => include_image!("icons/status/compacting.png"),
        Status::Waiting => include_image!("icons/status/waiting.png"),
        Status::Stalled | Status::Orphan | Status::Interrupted => {
            include_image!("icons/status/stalled.png")
        }
        Status::Limited => include_image!("icons/status/limited.png"),
        Status::Stopped => include_image!("icons/status/stopped.png"),
        Status::Completed if session.is_new => include_image!("icons/status/completed-new.png"),
        Status::Completed => include_image!("icons/status/completed.png"),
    }
}

/// 止まった絵。`design` がないか、描けなければ波にする。
///
/// 色は1つだけで、上のバーの明暗に合わせる。
fn still(design: Option<&IconDesign>, is_paused: bool) -> Image<'static> {
    const SIDE: u16 = 44;
    // macOS では、メニューバーの明暗に合わせて OS が色を付ける。
    #[cfg(not(target_os = "linux"))]
    let color = [0; 3];
    #[cfg(target_os = "linux")]
    let color = crate::linux::bar_color();
    let art = design.and_then(IconArt::new);
    let mut alpha = art.map_or_else(wave, |art| art.alpha(0.0, SIDE));
    if is_paused {
        // 止めている間は薄くする。
        for one in &mut alpha {
            *one = (u16::from(*one) * 115 / 255) as u8;
        }
    }
    Image::new_owned(painted(&alpha, color), SIDE.into(), SIDE.into())
}

/// 波の、止まった絵の濃さ。
fn wave() -> Vec<u8> {
    let image = include_image!("icons/tray/wave.png");
    image.rgba().iter().skip(3).step_by(4).copied().collect()
}

/// Linux では、トレイを表示する仕組みがデスクトップにないことがある。なければ、`limit` まで待つ。
pub fn tray_available(limit: Duration) -> bool {
    let since = Instant::now();
    loop {
        if cfg!(target_os = "macos") || has_tray_host() {
            return true;
        }
        if since.elapsed() >= limit {
            return false;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn has_tray_host() -> bool {
    Command::new("gdbus")
        .args(["call", "--session", "--dest", "org.freedesktop.DBus"])
        .args(["--object-path", "/org/freedesktop/DBus"])
        .args(["--method", "org.freedesktop.DBus.NameHasOwner"])
        .arg("org.kde.StatusNotifierWatcher")
        .output()
        .is_ok_and(|output| output.stdout.starts_with(b"(true"))
}

impl Desktop for SystemDesktop {
    fn autostart(&self) -> io::Result<bool> {
        self.app.autolaunch().is_enabled().map_err(io::Error::other)
    }

    fn set_autostart(&self, enabled: bool) -> io::Result<()> {
        let manager = self.app.autolaunch();
        let result = if enabled {
            manager.enable()
        } else {
            manager.disable()
        };
        result.map_err(io::Error::other)
    }

    fn is_placed(&self) -> bool {
        if tauri::is_dev() || bundle_type().is_none() {
            return false;
        }
        // ディスクイメージ、隔離されたアプリの仮の置き場所、ビルドした場所を除く。
        !cfg!(target_os = "macos")
            || std::env::current_exe().is_ok_and(|exe| {
                let own = std::env::home_dir().map(|home| home.join("Applications"));
                exe.starts_with("/Applications") || own.is_some_and(|own| exe.starts_with(own))
            })
    }

    fn program(&self) -> Option<PathBuf> {
        let program = std::env::current_exe().ok()?;
        // ディスクイメージ、隔離されたアプリの仮の置き場所、AppImage の中身は、終わるとなくなる。
        let text = program.to_string_lossy();
        let is_temporary = text.starts_with("/Volumes/")
            || text.starts_with("/tmp/.mount_")
            || text.contains("/AppTranslocation/");
        // Linux では、動いている間に入れ替えられると、もうない場所が返る。
        (!is_temporary && program.is_file()).then_some(program)
    }

    fn play_sound(&self, file: Option<&Path>) -> io::Result<()> {
        let mut command = if cfg!(target_os = "macos") {
            let mut command = Command::new("/usr/bin/afplay");
            command.arg(file.unwrap_or(Path::new("/System/Library/Sounds/Glass.aiff")));
            command
        } else {
            let mut command = Command::new("canberra-gtk-play");
            match file {
                Some(file) => command.arg("--file").arg(file),
                None => command.args(["--id", "complete"]),
            };
            command
        };
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // 待たないと、鳴り終わった後もプロセスの一覧に残る。
        thread::spawn(move || child.wait());
        Ok(())
    }

    fn notify(&self, title: &str, body: &str) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        if crate::notification::is_available() {
            crate::notification::show(title, body);
            return Ok(());
        }
        self.app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(io::Error::other)
    }

    #[cfg(target_os = "macos")]
    fn frontmost_app(&self) -> Option<String> {
        let front = self
            .frontmost
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        front.clone()
    }

    #[cfg(not(target_os = "macos"))]
    fn frontmost_app(&self) -> Option<String> {
        None
    }

    fn show_tray(&self, tray: &Tray) -> io::Result<()> {
        let Some(menu) = &self.tray else {
            return Ok(());
        };
        {
            let mut shown = menu.shown.lock().unwrap_or_else(|error| error.into_inner());
            if shown.as_ref() == Some(tray) {
                return Ok(());
            }
            *shown = Some(tray.clone());
        }
        menu.show(tray).map_err(io::Error::other)
    }

    #[cfg(target_os = "macos")]
    fn show_language(&self, language: &str) -> io::Result<()> {
        crate::app_menu::translate(&self.app, language).map_err(io::Error::other)
    }

    #[cfg(not(target_os = "macos"))]
    fn show_language(&self, _language: &str) -> io::Result<()> {
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn pick_path(&self, prompt: &PathPrompt) -> io::Result<Option<PathBuf>> {
        crate::path_panel::pick(&self.app, prompt)
    }

    #[cfg(not(target_os = "macos"))]
    fn pick_path(&self, prompt: &PathPrompt) -> io::Result<Option<PathBuf>> {
        use tauri_plugin_dialog::DialogExt;
        let mut dialog = (self.app.dialog().file())
            .set_title(&prompt.message)
            .set_directory(&prompt.start);
        if let Some(window) = crate::window::get(&self.app) {
            dialog = dialog.set_parent(&window);
        }
        let picked = if prompt.files {
            dialog.blocking_pick_file()
        } else {
            dialog.blocking_pick_folder()
        };
        picked
            .map(|path| path.into_path().map_err(io::Error::other))
            .transpose()
    }

    #[cfg(target_os = "macos")]
    fn pick_save(&self, name: &str) -> io::Result<Option<PathBuf>> {
        crate::path_panel::save(&self.app, name, &self.downloads())
    }

    #[cfg(not(target_os = "macos"))]
    fn pick_save(&self, name: &str) -> io::Result<Option<PathBuf>> {
        use tauri_plugin_dialog::DialogExt;
        let mut dialog = (self.app.dialog().file())
            .set_file_name(name)
            .set_directory(self.downloads());
        if let Some(window) = crate::window::get(&self.app) {
            dialog = dialog.set_parent(&window);
        }
        let picked = dialog.blocking_save_file();
        picked
            .map(|path| path.into_path().map_err(io::Error::other))
            .transpose()
    }

    #[cfg(target_os = "macos")]
    fn app_icon(&self, bundle_id: &str) -> Option<Vec<u8>> {
        crate::app_icon::png(bundle_id)
    }

    #[cfg(not(target_os = "macos"))]
    fn app_icon(&self, _bundle_id: &str) -> Option<Vec<u8>> {
        None
    }

    fn has_app(&self, app: Origin) -> bool {
        if app == Origin::Herdr {
            return shoherd_service::which("herdr").is_some();
        }
        #[cfg(target_os = "macos")]
        return shoherd_service::open::bundle_id(app).is_some_and(crate::app_icon::is_installed);
        #[cfg(not(target_os = "macos"))]
        return (self.app.path().home_dir())
            .is_ok_and(|home| shoherd_service::has_data(app, &home));
    }
}
