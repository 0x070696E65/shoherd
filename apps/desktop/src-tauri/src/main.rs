#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod app_icon;
#[cfg(target_os = "macos")]
mod app_menu;
mod desktop;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod menu_icons;
#[cfg(target_os = "macos")]
mod menu_motion;
mod motion;
#[cfg(target_os = "macos")]
mod notification;
#[cfg(target_os = "macos")]
mod path_panel;
mod placement;
#[cfg(target_os = "macos")]
mod pointer;
#[cfg(target_os = "macos")]
mod tray_art;
#[cfg(target_os = "linux")]
mod tray_motion;
#[cfg(target_os = "macos")]
mod tray_overlay;
mod update;
mod wave;
#[cfg(target_os = "macos")]
mod webview;
mod window;

use std::error::Error as StdError;
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use shoherd_adapters::{HarnessHomes, SystemProcesses, SystemResolver, SystemTraffic};
use shoherd_service::{
    Error, Ports, Request, Service, SystemAgent, SystemOpener, SystemSignals, SystemTrash,
    config_dir,
};
use tauri::{AppHandle, Manager, RunEvent, State, WindowEvent};

use crate::desktop::{SESSION_ITEM, SystemDesktop, tray_available};
use crate::update::SystemUpdater;
use crate::window::Screen;

/// 画面が見えている間と、隠れている間の監視の間隔。
const SHOWN: Duration = Duration::from_secs(2);
const HIDDEN: Duration = Duration::from_secs(5);
/// SIGTERM の後、終わるのを待つ時間。
const GRACE: Duration = Duration::from_secs(5);
/// ログイン時の起動では、画面を出さない。
const HIDDEN_ARG: &str = "--hidden";
/// ログインした直後に、デスクトップのトレイができるのを待つ時間。
const TRAY_WAIT: Duration = Duration::from_secs(15);

struct App {
    service: Arc<Service>,
    /// 次の監視を待たずに始めさせる
    wake: Sender<()>,
    has_tray: bool,
}

/// 画面からの依頼はすべてここを通る。
#[tauri::command]
async fn call(
    state: State<'_, App>,
    screen: State<'_, Screen>,
    request: Request,
) -> Result<Value, Error> {
    let is_made = matches!(
        request,
        Request::CreateSound { .. } | Request::CreateIcon { .. }
    );
    let _keep = screen.keep(is_made);
    let service = state.service.clone();
    // 計測や終了の待ちで、ほかの依頼を止めない。
    let work = tauri::async_runtime::spawn_blocking(move || pooled(|| service.handle(request)));
    work.await
        .map_err(|error| Error::Failed(error.to_string()))?
}

/// 途中で使った macOS のオブジェクトを、終わったときに解放する。メインスレッドのほかでは、
/// こうしないとスレッドが終わるまで残る。
fn pooled<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "macos")]
    return objc2::rc::autoreleasepool(|_| work());
    #[cfg(not(target_os = "macos"))]
    work()
}

fn main() -> Result<ExitCode, Box<dyn StdError>> {
    if is_command(std::env::args_os()) {
        return shoherd_cli::start();
    }
    open_app();
    Ok(ExitCode::SUCCESS)
}

/// `shoherd` という名前のリンクから呼ばれたか、コマンドの引数が付いているか。
///
/// コマンドをアプリと別のファイルにすると、アプリだけが新しくなり、結果が食い違う。
fn is_command(mut args: impl Iterator<Item = OsString>) -> bool {
    let program = args.next().unwrap_or_default();
    // Finder は、アプリを開くときに `-psn_` で始まる番号を付けることがある。
    let is_app =
        |first: &OsString| first == HIDDEN_ARG || first.as_encoded_bytes().starts_with(b"-psn_");
    Path::new(&program).file_name() == Some("shoherd".as_ref())
        || args.next().is_some_and(|first| !is_app(&first))
}

fn open_app() {
    #[cfg(target_os = "linux")]
    linux::prepare();
    let app = tauri::Builder::default()
        // 二重に起動したら、先に動いているほうの画面を出す。最初に登録する必要がある。
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("ShoHerd")
                .args([HIDDEN_ARG])
                .build(),
        );
    #[cfg(not(target_os = "macos"))]
    let app = app.plugin(tauri_plugin_dialog::init());
    #[cfg(target_os = "macos")]
    let app = app.menu(app_menu::create);
    app.manage(Screen::default())
        .invoke_handler(tauri::generate_handler![call])
        // トレイとアプリのメニューの両方から届く。
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show(app),
            "settings" => show_settings(app),
            "check-update" => check_update(app),
            "update" => update::install(app),
            "quit" => app.exit(0),
            id => {
                if let Some(id) = id.strip_prefix(SESSION_ITEM) {
                    open_session(app, id.to_owned());
                }
            }
        })
        .setup(setup)
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let state = window.state::<App>();
                if state.has_tray {
                    api.prevent_close();
                    window::close(window);
                    show_in_dock(window.app_handle(), state.service.settings().show_in_dock);
                } else {
                    window::accept_place(window);
                }
            }
            WindowEvent::Focused(true) => {
                attention(window.app_handle(), true);
                attention(window.app_handle(), false);
                #[cfg(target_os = "macos")]
                if let Some(window) = window::get(window.app_handle()) {
                    pointer::track_always(&window);
                }
            }
            #[cfg(target_os = "macos")]
            WindowEvent::Resized(_) => {
                if let Some(window) = window::get(window.app_handle()) {
                    window::mark_fullscreen(&window);
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("ShoHerd を起動できませんでした")
        .run(|app, event| match event {
            // 番号がないのは、ウィンドウがなくなったことによる終了。トレイには残る。
            RunEvent::ExitRequested {
                code: None, api, ..
            } if app.state::<App>().has_tray => {
                api.prevent_exit();
                window::gone(app);
            }
            RunEvent::Exit => {
                window::exit(app);
                if let Some(state) = app.try_state::<App>() {
                    state.service.cancel_all_logins();
                    state.service.forget_contexts();
                    state.service.stop_traffic();
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show(app),
            _ => {}
        });
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn StdError>> {
    let read_only = std::env::var_os("SHOHERD_READ_ONLY").is_some_and(|value| !value.is_empty());
    let at_login = std::env::args().any(|arg| arg == HIDDEN_ARG);
    let has_tray = tray_available(if at_login { TRAY_WAIT } else { Duration::ZERO });
    let config_dir = config_dir()?;
    app.state::<Screen>().load_placement(&config_dir, read_only);
    window::watch_displays(app.handle());
    let desktop = SystemDesktop::new(app.handle(), has_tray)?;
    let service = Arc::new(Service::new(
        HarnessHomes::from_env()?,
        &config_dir,
        Box::<SystemProcesses>::default(),
        Ports {
            signals: Box::new(SystemSignals),
            trash: Box::new(SystemTrash),
            opener: Box::new(SystemOpener),
            desktop: Box::new(desktop),
            agent: Box::new(SystemAgent),
            updater: Box::new(SystemUpdater(app.handle().clone())),
            traffic: Box::<SystemTraffic>::default(),
            resolver: Arc::new(SystemResolver),
            now: Box::new(|| jiff::Timestamp::now().as_millisecond()),
            grace: GRACE,
            home: std::env::home_dir(),
            system_language: sys_locale::get_locale().unwrap_or_default(),
        },
        read_only,
    ));

    // 前に強制的に終わらせたときの残りを消す。
    service.forget_contexts();

    let (wake, woken) = channel();
    let in_dock = service.settings().show_in_dock;
    app.manage(App {
        service: service.clone(),
        wake,
        has_tray,
    });
    show_in_dock(app.handle(), in_dock);
    service.show_language();

    service.enable_autostart_once();

    // トレイがないと画面を出す手段がないので、隠さない。更新した後も、済んだことを見せる。
    let updated = service.take_updated();
    if !has_tray || updated.is_some() || !at_login {
        show(app.handle());
    }
    if let Some(version) = updated {
        window::tell(app.handle(), "updated", &json!(version));
    }

    let handle = app.handle().clone();
    thread::Builder::new()
        .name("monitor".into())
        .spawn(move || watch(&handle, &service, &woken))?;
    Ok(())
}

fn watch(app: &AppHandle, service: &Arc<Service>, woken: &Receiver<()>) {
    loop {
        pooled(|| service.step());
        update::check_if_due(service);
        window::release_unused(app);
        window::observe_place(app);
        let shown = window::get(app).is_some_and(|window| window.is_visible().unwrap_or(true));
        let interval = if shown { SHOWN } else { HIDDEN };
        if woken.recv_timeout(interval) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
    }
}

/// 新しく終わったものを見せるメニューか画面を、開いた（`open`）か、見終わった。
fn attention(app: &AppHandle, open: bool) {
    let Some(service) = app.try_state::<App>().map(|state| state.service.clone()) else {
        return;
    };
    if open {
        service.open_attention();
    } else {
        // トレイを描き直すのにメインスレッドを使うので、ここでは待たない。
        thread::spawn(move || service.close_attention());
    }
}

/// 手前のアプリが変わった。見終わったものがあるかもしれないので、すぐに印を見直す。
#[cfg(target_os = "macos")]
fn front_changed(app: &AppHandle) {
    let Some(service) = app.try_state::<App>().map(|state| state.service.clone()) else {
        return;
    };
    thread::spawn(move || service.refresh_tray());
}

/// 画面を手前に出し、すぐに調べ直す。
fn show(app: &AppHandle) {
    // Dock に出ないアプリには、画面上部のメニューバーも出ない。画面がある間は Dock にも出す。
    show_in_dock(app, true);
    window::open(app);
    if let Some(state) = app.try_state::<App>() {
        let _ = state.wake.send(());
    }
}

fn show_settings(app: &AppHandle) {
    show(app);
    window::tell(app, "open-settings", &Value::Null);
}

/// 調べるのも、結果を出すのも、設定の「アップデート」に任せる。
fn check_update(app: &AppHandle) {
    show(app);
    window::tell(app, "check-update", &Value::Null);
}

/// 元のツールを開く。開けなければ画面を出し、案内を React に出させる。
fn open_session(app: &AppHandle, id: String) {
    let app = app.clone();
    // アプリを開き終わるまで、メニューの操作を止めない。
    thread::spawn(move || {
        let error = app.state::<App>().service.open_session(&id).err();
        if error.is_some() {
            show(&app);
        } else if window::get(&app).is_none() {
            return;
        }
        window::tell(&app, "session-opened", &json!({"id": id, "error": error}));
    });
}

#[cfg_attr(not(target_os = "macos"), expect(unused_variables))]
fn show_in_dock(app: &AppHandle, visible: bool) {
    #[cfg(target_os = "macos")]
    let _ = app.set_dock_visibility(visible);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_and_the_name_decide_whether_it_is_the_command() {
        let is_command = |args: &[&str]| is_command(args.iter().map(OsString::from));
        let app = "/Applications/ShoHerd.app/Contents/MacOS/shoherd-desktop";
        assert!(!is_command(&[app]));
        assert!(!is_command(&[app, HIDDEN_ARG]));
        assert!(!is_command(&[app, "-psn_0_12345"]));
        assert!(is_command(&[app, "mcp"]));
        assert!(is_command(&[app, "--version"]));
        assert!(is_command(&["/home/me/.local/bin/shoherd"]));
        assert!(!is_command(&[]));
    }
}
