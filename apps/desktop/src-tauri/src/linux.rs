//! Linux の窓と描画の決まり。

use std::env;

/// `main` の最初に呼ぶ。GTK と WebKit は、使い始めるときにだけ読む。
pub fn prepare() {
    // Wayland では、トレイから開いた窓を手前に出せず、位置も覚えられない。X11 の窓なら、どちらもできる。
    // X11 がなければ、ほかの方法で動かす。
    gtk::gdk::set_allowed_backends("x11,*");

    // GPU のない PC では、GPU の代わりを CPU がするため、画面を出している間 CPU を使い続け、メモリも2倍使う。
    // 窓を作った後に `WebKitSettings` で変えると、描画のプロセスが落ちる。
    set_own("WEBKIT_DISABLE_DMABUF_RENDERER");
    // GNOME が X11 の窓に付けるタイトルバーは、窓が暗い配色を求めても明るいままになる。GTK に描かせる。
    if is_gnome() {
        set_own("GTK_CSD");
    }
}

/// この環境変数を、自分のためだけに `1` にする。利用者が決めていれば、それに従う。
fn set_own(name: &'static str) {
    if env::var_os(name).is_none() {
        // SAFETY: `main` の最初なので、まだほかのスレッドはない。
        unsafe { env::set_var(name, "1") };
        shoherd_service::open::keep_own(name);
    }
}

fn is_gnome() -> bool {
    let desktops = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    desktops.split(':').any(|name| name == "GNOME")
}

/// 上のバーに出すアイコンの色。
///
/// GNOME のバーはいつも暗い。ほかのデスクトップは分からないので、明るくても暗くても見える色にする。
pub fn bar_color() -> [u8; 3] {
    if is_gnome() { [255; 3] } else { [160; 3] }
}
