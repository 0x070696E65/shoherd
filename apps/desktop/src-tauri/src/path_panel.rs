//! フォルダかファイルか、保存する場所を選ぶ、macOS の標準の画面。
//!
//! ログの場所は `.claude`、コマンドは `.local/bin` のような隠しフォルダにあるので、隠しフォルダも見せる。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWindow};
use objc2_foundation::{NSString, NSURL};
use shoherd_service::PathPrompt;
use tauri::AppHandle;

/// すでにあるフォルダかファイルを選ばせる。
pub fn pick(app: &AppHandle, prompt: &PathPrompt) -> io::Result<Option<PathBuf>> {
    let prompt = prompt.clone();
    ask(app, move |main| {
        Retained::into_super(open_panel(main, &prompt))
    })
}

/// 書き出したファイルを保存する場所を選ばせる。同じ名前のファイルがあれば、macOS が上書きするかを聞く。
///
/// 何も決めないと、設定でログの場所に選んだフォルダ（`.claude` など）から始まる。初めては `start` から、
/// 次からは前に保存した場所から始める。
pub fn save(app: &AppHandle, name: &str, start: &Path) -> io::Result<Option<PathBuf>> {
    let name = name.to_owned();
    let start = start.to_owned();
    ask(app, move |main| {
        let panel = NSSavePanel::savePanel(main);
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        panel.setCanCreateDirectories(true);
        panel.setDirectoryURL(NSURL::from_directory_path(&start).as_deref());
        // 名前を付けると、前に使った場所が、ほかの画面と分けて残る。残っていれば、上の場所に代わる。
        panel.setIdentifier(Some(&NSString::from_str("export")));
        panel
    })
}

/// ウィンドウに付けて出し、選び終わるまで待つ。メインスレッドでは呼ばない。
fn ask(
    app: &AppHandle,
    panel: impl FnOnce(MainThreadMarker) -> Retained<NSSavePanel> + Send + 'static,
) -> io::Result<Option<PathBuf>> {
    let (picked, answer) = channel();
    let handle = app.clone();
    app.run_on_main_thread(move || show(&handle, panel, picked))
        .map_err(io::Error::other)?;
    answer.recv().map_err(io::Error::other)
}

/// 出せなければ `picked` を捨てる。待っている側には失敗として伝わる。
fn show(
    app: &AppHandle,
    panel: impl FnOnce(MainThreadMarker) -> Retained<NSSavePanel>,
    picked: Sender<Option<PathBuf>>,
) {
    let window = crate::window::get(app);
    let window = window.and_then(|window| window.ns_window().ok());
    let (Some(window), Some(main)) = (window, MainThreadMarker::new()) else {
        return;
    };
    // SAFETY: 選び終わるまで画面からの頼みごとが残り、ウィンドウは壊されない。メインスレッドで使う。
    let window: &NSWindow = unsafe { &*window.cast() };
    let panel = panel(main);
    let answered = {
        let panel = panel.clone();
        RcBlock::new(move |response: NSModalResponse| {
            let url = (response == NSModalResponseOK).then(|| panel.URL());
            let _ = picked.send(url.flatten().and_then(|url| url.to_file_path()));
        })
    };
    panel.beginSheetModalForWindow_completionHandler(window, &answered);
}

fn open_panel(main: MainThreadMarker, prompt: &PathPrompt) -> Retained<NSOpenPanel> {
    let panel = NSOpenPanel::openPanel(main);
    panel.setCanChooseDirectories(!prompt.files);
    panel.setCanChooseFiles(prompt.files);
    // 別のアカウントのために、新しいフォルダを作れるようにする。
    panel.setCanCreateDirectories(!prompt.files);
    // コマンドは、版ごとのファイルへのリンクのことが多い。たどると、更新した後に見つからなくなる。
    panel.setResolvesAliases(!prompt.files);
    panel.setShowsHiddenFiles(true);
    panel.setMessage(Some(&NSString::from_str(&prompt.message)));
    panel.setPrompt(Some(&NSString::from_str(&prompt.choose)));
    panel.setDirectoryURL(NSURL::from_directory_path(&prompt.start).as_deref());
    panel
}
