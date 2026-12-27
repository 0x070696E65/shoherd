//! ほかのアプリを使っている間も、画面の上のポインターに反応させる。
//!
//! WebKit は、ウィンドウが手前にないと、マウスの動きもカーソルの形も扱わない。Chromium は扱うため、
//! ほかのアプリと行き来すると、ShoHerd だけ反応しないように見える。

use std::ffi::{CStr, c_int, c_void};

use objc2::ffi::{class_addMethod, method_getTypeEncoding};
use objc2::runtime::{AnyClass, Bool, Imp, Sel};
use objc2::{AnyThread, ClassType, sel};
use objc2_app_kit::{NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow};
use objc2_foundation::{NSNumber, NSString};
use tauri::WebviewWindow;

/// メインスレッドで、ウィンドウを作った後に呼ぶ。
pub fn follow_while_inactive(window: &WebviewWindow) {
    say_key_window();
    set_cursor_in_background();
    track_always(window);
}

/// WebKit のマウスの追跡を、ウィンドウが手前にないときも続けさせる。何度呼んでもよい。
///
/// WebKit は、スクロールバーの設定が変わると追跡を作り直す。
pub fn track_always(window: &WebviewWindow) {
    let _ = window.with_webview(|webview| {
        // SAFETY: このウィンドウの WKWebView で、`with_webview` はメインスレッドで呼ぶ。
        let view: &NSView = unsafe { &*webview.inner().cast() };
        let when = NSTrackingAreaOptions::ActiveWhenFirstResponder
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::ActiveInActiveApp;
        for area in &view.trackingAreas() {
            let options = area.options();
            if !options.intersects(when) {
                continue;
            }
            // SAFETY: 範囲、受け手、付属の情報は元のまま。変えるのは働く条件だけ。
            let always = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    area.rect(),
                    options.difference(when) | NSTrackingAreaOptions::ActiveAlways,
                    area.owner().as_deref(),
                    area.userInfo().as_deref(),
                )
            };
            view.removeTrackingArea(&area);
            view.addTrackingArea(&always);
        }
    });
}

/// WebKit は `isKeyWindow` を見て、マウスの動きを捨てるかを決める。キーの入力先は AppKit が
/// 別に覚えているので、ここで「はい」と答えても変わらない。
fn say_key_window() {
    unsafe extern "C-unwind" fn yes(_: &NSWindow, _: Sel) -> Bool {
        Bool::YES
    }
    let method = NSWindow::class().instance_method(sel!(isKeyWindow));
    let (Some(class), Some(method)) = (AnyClass::get(c"TaoWindow"), method) else {
        return;
    };
    let getter: unsafe extern "C-unwind" fn(&NSWindow, Sel) -> Bool = yes;
    // SAFETY: 引数と戻り値は NSWindow の `isKeyWindow` と同じ。tao の型にはこのメソッドがないので、
    // 既にあるものを置き換えない。
    unsafe {
        let imp =
            std::mem::transmute::<unsafe extern "C-unwind" fn(&NSWindow, Sel) -> Bool, Imp>(getter);
        class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(isKeyWindow),
            imp,
            method_getTypeEncoding(method),
        );
    }
}

/// 手前にないアプリが変えたカーソルの形を、OS は無視する。Chromium と同じ設定で受け付けさせる。
///
/// 公開されていない設定なので、なければ何もしない。その場合も、カーソルの形が変わらないだけで済む。
fn set_cursor_in_background() {
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }
    /// 読み込み済みのすべてのライブラリから探す
    const RTLD_DEFAULT: *mut c_void = -2_isize as *mut c_void;
    type MainConnection = unsafe extern "C" fn() -> c_int;
    type SetProperty = unsafe extern "C" fn(c_int, c_int, *const c_void, *const c_void) -> c_int;
    // SAFETY: 名前は NUL で終わる文字列。
    let find = |name: &CStr| unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
    let (main, set) = (
        find(c"CGSMainConnectionID"),
        find(c"CGSSetConnectionProperty"),
    );
    if main.is_null() || set.is_null() {
        return;
    }
    let (key, value) = (
        NSString::from_str("SetsCursorInBackground"),
        NSNumber::new_bool(true),
    );
    // SAFETY: Chromium が使っているのと同じ型。NSString と NSNumber は CFString と CFBoolean として渡せる。
    unsafe {
        let main = std::mem::transmute::<*mut c_void, MainConnection>(main);
        let set = std::mem::transmute::<*mut c_void, SetProperty>(set);
        let connection = main();
        set(
            connection,
            connection,
            (&raw const *key).cast(),
            (&raw const *value).cast(),
        );
    }
}
