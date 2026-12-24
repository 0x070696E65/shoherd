//! フォルダを選ぶ、macOS の標準の画面。
//!
//! ログの場所は `.claude` のような隠しフォルダなので、隠しフォルダも見せる。

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};

use block2::RcBlock;
use capataz_service::FolderPrompt;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSWindow};
use objc2_foundation::{NSString, NSURL};
use tauri::{AppHandle, Manager};

/// ウィンドウに付けて出し、選び終わるまで待つ。メインスレッドでは呼ばない。
pub fn pick(app: &AppHandle, prompt: &FolderPrompt) -> io::Result<Option<PathBuf>> {
    let (picked, answer) = channel();
    let (handle, prompt) = (app.clone(), prompt.clone());
    app.run_on_main_thread(move || show(&handle, &prompt, picked))
        .map_err(io::Error::other)?;
    answer.recv().map_err(io::Error::other)
}

/// 出せなければ `picked` を捨てる。待っている側には失敗として伝わる。
fn show(app: &AppHandle, prompt: &FolderPrompt, picked: Sender<Option<PathBuf>>) {
    let window = app.get_webview_window("main");
    let window = window.and_then(|window| window.ns_window().ok());
    let (Some(window), Some(main)) = (window, MainThreadMarker::new()) else {
        return;
    };
    // SAFETY: アプリが終わるまで残るウィンドウで、メインスレッドで使う。
    let window: &NSWindow = unsafe { &*window.cast() };
    let panel = NSOpenPanel::openPanel(main);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setShowsHiddenFiles(true);
    panel.setMessage(Some(&NSString::from_str(&prompt.message)));
    panel.setPrompt(Some(&NSString::from_str(&prompt.choose)));
    panel.setDirectoryURL(NSURL::from_directory_path(&prompt.start).as_deref());
    let answered = {
        let panel = panel.clone();
        RcBlock::new(move |response: NSModalResponse| {
            let url = (response == NSModalResponseOK).then(|| panel.URL());
            let _ = picked.send(url.flatten().and_then(|url| url.to_file_path()));
        })
    };
    panel.beginSheetModalForWindow_completionHandler(window, &answered);
}
