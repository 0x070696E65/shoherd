#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod app_icon;
mod desktop;
#[cfg(target_os = "macos")]
mod folder_panel;
#[cfg(target_os = "macos")]
mod menu_icons;
#[cfg(target_os = "macos")]
mod menu_motion;
#[cfg(target_os = "macos")]
mod notification;
#[cfg(target_os = "macos")]
mod pointer;
#[cfg(target_os = "macos")]
mod tray_art;
#[cfg(target_os = "macos")]
mod tray_overlay;
#[cfg(any(target_os = "macos", test))]
mod wave;

use std::error::Error as StdError;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use capataz_adapters::{HarnessHomes, SystemProcesses};
use capataz_service::{
    Error, Ports, Request, Service, SystemAgent, SystemOpener, SystemSignals, SystemTrash,
    config_dir,
};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, State, WebviewWindowBuilder, WindowEvent};

use crate::desktop::{SESSION_ITEM, SystemDesktop, tray_available};

/// 画面が見えている間と、隠れている間の監視の間隔。
const SHOWN: Duration = Duration::from_secs(2);
const HIDDEN: Duration = Duration::from_secs(5);
/// SIGTERM の後、終わるのを待つ時間。
const GRACE: Duration = Duration::from_secs(5);
/// ログイン時の起動では、画面を出さない。
const HIDDEN_ARG: &str = "--hidden";

struct App {
    service: Arc<Service>,
    /// 次の監視を待たずに始めさせる
    wake: Sender<()>,
    has_tray: bool,
}

/// 画面からの依頼はすべてここを通る。
#[tauri::command]
async fn call(state: State<'_, App>, request: Request) -> Result<Value, Error> {
    let service = state.service.clone();
    // 計測や終了の待ちで、ほかの依頼を止めない。
    let work = tauri::async_runtime::spawn_blocking(move || service.handle(request));
    work.await
        .map_err(|error| Error::Failed(error.to_string()))?
}

fn main() {
    let app = tauri::Builder::default()
        // 二重に起動したら、先に動いているほうの画面を出す。最初に登録する必要がある。
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .args([HIDDEN_ARG])
                .build(),
        );
    #[cfg(not(target_os = "macos"))]
    let app = app.plugin(tauri_plugin_dialog::init());
    app.invoke_handler(tauri::generate_handler![call])
        // トレイとアプリのメニューの両方から届く。
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show(app),
            "settings" => show_settings(app),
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
                    let _ = window.hide();
                    show_in_dock(window.app_handle(), state.service.settings().show_in_dock);
                }
            }
            WindowEvent::Focused(true) => {
                attention(window.app_handle(), true);
                attention(window.app_handle(), false);
                #[cfg(target_os = "macos")]
                if let Some(webview) = window.app_handle().get_webview_window("main") {
                    pointer::track_always(&webview);
                }
            }
            #[cfg(target_os = "macos")]
            WindowEvent::Resized(_) => mark_fullscreen(window),
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("Capataz を起動できませんでした")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show(_app);
            }
        });
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn StdError>> {
    let read_only = std::env::var_os("CAPATAZ_READ_ONLY").is_some_and(|value| !value.is_empty());
    let has_tray = tray_available();
    let desktop = SystemDesktop::new(app.handle(), has_tray)?;
    let service = Arc::new(Service::new(
        HarnessHomes::from_env()?,
        &config_dir()?,
        Box::<SystemProcesses>::default(),
        Ports {
            signals: Box::new(SystemSignals),
            trash: Box::new(SystemTrash),
            opener: Box::new(SystemOpener),
            desktop: Box::new(desktop),
            agent: Box::new(SystemAgent),
            now: Box::new(|| jiff::Timestamp::now().as_millisecond()),
            grace: GRACE,
            home: std::env::home_dir(),
            system_language: sys_locale::get_locale().unwrap_or_default(),
        },
        read_only,
    ));

    let (wake, woken) = channel();
    let in_dock = service.settings().show_in_dock;
    app.manage(App {
        service: service.clone(),
        wake,
        has_tray,
    });
    show_in_dock(app.handle(), in_dock);
    #[cfg(target_os = "macos")]
    desktop::add_settings_to_app_menu(app.handle())?;

    // 画面からの依頼を受けられるようになってから、画面を作る。
    let window =
        WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?.build()?;
    #[cfg(target_os = "macos")]
    pointer::follow_while_inactive(&window);
    #[cfg(not(target_os = "macos"))]
    drop(window);
    // トレイがないと画面を出す手段がないので、隠さない。
    if !has_tray || !std::env::args().any(|arg| arg == HIDDEN_ARG) {
        show(app.handle());
    }

    let handle = app.handle().clone();
    thread::Builder::new()
        .name("monitor".into())
        .spawn(move || watch(&handle, &service, &woken))?;
    Ok(())
}

fn watch(app: &AppHandle, service: &Service, woken: &Receiver<()>) {
    loop {
        service.step();
        let shown = app
            .get_webview_window("main")
            .is_some_and(|window| window.is_visible().unwrap_or(true));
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
    if service.has_unnoticed() {
        thread::spawn(move || service.refresh_tray());
    }
}

/// 画面を手前に出し、すぐに調べ直す。
fn show(app: &AppHandle) {
    // Dock に出ないアプリには、画面上部のメニューバーも出ない。画面がある間は Dock にも出す。
    show_in_dock(app, true);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    if let Some(state) = app.try_state::<App>() {
        let _ = state.wake.send(());
    }
}

fn show_settings(app: &AppHandle) {
    show(app);
    if let Some(webview) = app.get_webview_window("main") {
        let _ = webview.eval("dispatchEvent(new Event('open-settings'))");
    }
}

/// 元のツールを開く。開けなければ画面を出し、案内を React に出させる。
fn open_session(app: &AppHandle, id: String) {
    let app = app.clone();
    // アプリを開き終わるまで、メニューの操作を止めない。
    thread::spawn(move || {
        let error = app.state::<App>().service.open_session(&id).err();
        if error.is_some() {
            show(&app);
        }
        if let Some(webview) = app.get_webview_window("main") {
            let detail = json!({"id": id, "error": error});
            let _ = webview.eval(format!(
                "dispatchEvent(new CustomEvent('session-opened', {{ detail: {detail} }}))"
            ));
        }
    });
}

#[cfg_attr(not(target_os = "macos"), expect(unused_variables))]
fn show_in_dock(app: &AppHandle, visible: bool) {
    #[cfg(target_os = "macos")]
    let _ = app.set_dock_visibility(visible);
}

/// 全画面では信号機のボタンが消えるので、ヘッダーの左の余白をなくす。
#[cfg(target_os = "macos")]
fn mark_fullscreen(window: &tauri::Window) {
    let fullscreen = window.is_fullscreen().unwrap_or(false);
    if let Some(webview) = window.app_handle().get_webview_window("main") {
        let _ = webview.eval(format!(
            "document.documentElement.classList.toggle('fullscreen', {fullscreen})"
        ));
    }
}
