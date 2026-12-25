//! WebKit の、公開されていない設定。

use objc2::runtime::{AnyObject, Bool};
use objc2::{msg_send, sel};
use tauri::WebviewWindow;

/// GPU ではなく CPU で描かせる。
///
/// GPU で描くと、WebKit の GPU のプロセスが作業用に 100 MB ほどを持ち続ける。Capataz の画面は文字と
/// 小さなアイコンだけなので、CPU で描いても速さは変わらない。
///
/// 公開されていない設定なので、なければ何もしない。その場合も、メモリを多く使うだけで済む。
pub fn draw_in_memory(window: &WebviewWindow) {
    let _ = window.with_webview(|webview| {
        // SAFETY: このウィンドウの WKWebView で、`with_webview` はメインスレッドで呼ぶ。
        // 引数の型は WebKit の WKPreferencesPrivate.h と同じ。
        unsafe {
            let view: &AnyObject = &*webview.inner().cast();
            let configuration: *mut AnyObject = msg_send![view, configuration];
            let preferences: *mut AnyObject = msg_send![configuration, preferences];
            let setter = sel!(_setAcceleratedDrawingEnabled:);
            let can_set: Bool = msg_send![preferences, respondsToSelector: setter];
            if can_set.as_bool() {
                let _: () = msg_send![preferences, _setAcceleratedDrawingEnabled: Bool::NO];
            }
        }
    });
}
