//! 画面。閉じた後しばらくしたら壊してメモリを手放し、次に開くときに作り直す。
//!
//! 画面は WebKit の別プロセスが描き、隠しただけでは 100 MB 前後を持ち続ける。監視とトレイは画面が
//! なくても動くので、使わない間はその分を空ける。
//!
//! 決まりは `specs/Window.tla` に書く。位置と大きさは `placement.rs` が覚える。ウィンドウを触るのは
//! メインスレッドだけにする。

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize,
    WebviewWindow, WebviewWindowBuilder, Window,
};

use crate::placement::{Area, Place, Placement, SETTLE};
#[cfg(target_os = "macos")]
use crate::{pointer, webview};

const LABEL: &str = "main";
/// 閉じてから壊すまでの時間。その間に開き直せば、スクロールの位置なども元のまま。
const KEEP: Duration = Duration::from_secs(3 * 60);

#[derive(Default)]
pub struct Screen {
    /// 画面から受けて、まだ答えていない頼みごとの数
    calls: AtomicUsize,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// 閉じた時刻。その後に頼みごとへ答えたら、その時刻。出している間と、作ってもらったものが
    /// 閉じている間にできたときは `None`
    closed: Option<Instant>,
    /// 壊すよう頼んでから、OS がウィンドウをなくすまでの間か
    is_dying: bool,
    /// 壊している途中に開かれたか
    is_wanted: bool,
    /// 渡せる画面がない間に届いた知らせ
    held: Vec<String>,
    placement: Placement,
}

impl Screen {
    /// 前に使った位置と大きさを読む。画面を出す前に呼ぶ。
    pub fn load_placement(&self, dir: &Path, read_only: bool) {
        self.state().placement = Placement::load(dir.join("window.json"), read_only);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// 頼みごとに答えるまで、画面を壊させない。時間をかけて作ってもらうもの（`is_made`）は、画面にしか
    /// 残らないので、できた後も一度開かれるまで壊させない。
    pub fn keep(&self, is_made: bool) -> Keep<'_> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Keep {
            screen: self,
            is_made,
        }
    }

    /// 閉じてから時間がたち、答えを待っている頼みごともないか。
    fn is_unused(&self, now: Instant) -> bool {
        let state = self.state();
        self.calls.load(Ordering::SeqCst) == 0
            && !state.is_dying
            && state.closed.is_some_and(|at| now >= at + KEEP)
    }
}

pub struct Keep<'a> {
    screen: &'a Screen,
    is_made: bool,
}

impl Drop for Keep<'_> {
    fn drop(&mut self) {
        {
            // 閉じている間に出た結果も、開き直して見られるように、答えてから数え直す。
            let closed = &mut self.screen.state().closed;
            *closed = closed.filter(|_| !self.is_made).map(|_| Instant::now());
        }
        self.screen.calls.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn get(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// 手前に出す。なければ作る。
pub fn open(app: &AppHandle) {
    on_main(app, |app| {
        let screen = app.state::<Screen>();
        let was_closed = {
            let mut state = screen.state();
            if state.is_dying {
                state.is_wanted = true;
                return;
            }
            state.closed.take().is_some()
        };
        let existing = get(app);
        let is_opening = was_closed || existing.is_none();
        let place = is_opening.then(|| place_to_open(app)).flatten();
        let window = match existing.map_or_else(|| create(app, place.as_ref()), Ok) {
            Ok(window) => window,
            Err(error) => {
                eprintln!("could not open the window: {error}");
                // トレイもなければ、利用者から見えないまま動き続けてしまう。
                if !app.state::<crate::App>().has_tray {
                    app.exit(1);
                }
                return;
            }
        };
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if is_opening {
            // macOS は、隠れていたウィンドウを出すとき、画面からはみ出した分を押し戻す。
            place.inspect(|place| put(&window, place));
            let place = self::place(&window.as_ref().window());
            screen.state().placement.start_from(place);
        }
    });
}

/// 隠す。壊すのは、しばらく使われなかった後。
pub fn close(window: &Window) {
    // Linux では、隠した後の位置が分からない。
    accept_place(window);
    let _ = window.hide();
    window.state::<Screen>().state().closed = Some(Instant::now());
}

/// 閉じたまま使われていなければ壊す。監視のたびに呼ぶ。
pub fn release_unused(app: &AppHandle) {
    if !app.state::<Screen>().is_unused(Instant::now()) {
        return;
    }
    on_main(app, |app| {
        let screen = app.state::<Screen>();
        // 頼んでから順番が来るまでに、開かれたかもしれない。
        let Some(window) = get(app).filter(|_| screen.is_unused(Instant::now())) else {
            return;
        };
        screen.state().is_dying = true;
        if window.destroy().is_err() {
            screen.state().is_dying = false;
        }
    });
}

/// OS がウィンドウをなくし終えた。途中で開かれていたら、作り直す。
pub fn gone(app: &AppHandle) {
    let is_wanted = {
        let screen = app.state::<Screen>();
        let mut state = screen.state();
        state.is_dying = false;
        state.closed = None;
        std::mem::take(&mut state.is_wanted)
    };
    if is_wanted {
        open(app);
    }
}

/// 画面に知らせる。React が動き始める前でも、壊れている途中でも、後から読めるようにする。
pub fn tell(app: &AppHandle, kind: &str, detail: &Value) {
    let message = serde_json::json!({ "type": kind, "detail": detail });
    let script =
        format!("(window.notices ??= []).push({message}); dispatchEvent(new Event('notice'))");
    on_main(app, move |app| {
        let screen = app.state::<Screen>();
        let is_dying = screen.state().is_dying;
        match get(app).filter(|_| !is_dying) {
            // 読み込みが始まるまでは、wry がためておく。
            Some(window) => drop(window.eval(script)),
            None => screen.state().held.push(script),
        }
    });
}

fn create(app: &AppHandle, place: Option<&Place>) -> tauri::Result<WebviewWindow> {
    let mut builder = WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?;
    if let Some(place) = place {
        let area = place.window;
        builder = builder
            .inner_size(area.width.into(), area.height.into())
            .position(area.x.into(), area.y.into())
            .maximized(place.maximized);
    }
    #[cfg(target_os = "linux")]
    {
        // 画面は暗い配色だけなので、GTK が描くタイトルバーと選択欄の一覧も合わせる。
        builder = builder
            .theme(Some(tauri::Theme::Dark))
            .initialization_script("document.documentElement.classList.add('linux')");
    }
    #[cfg(target_os = "macos")]
    {
        // 閉じるなどのボタンは、このウィンドウの中身に重ねてある。
        builder = builder
            .initialization_script("document.documentElement.classList.add('window-buttons')")
            .on_page_load(|window, _| mark_fullscreen(&window));
    }
    let window = builder.build()?;
    #[cfg(target_os = "macos")]
    {
        webview::draw_in_memory(&window);
        pointer::follow_while_inactive(&window);
    }
    let held = std::mem::take(&mut app.state::<Screen>().state().held);
    for script in held {
        let _ = window.eval(script);
    }
    Ok(window)
}

fn put(window: &WebviewWindow, place: &Place) {
    if place.maximized || window.is_fullscreen().unwrap_or(true) {
        return;
    }
    let area = place.window;
    let _ = window.set_size(LogicalSize::new(area.width, area.height));
    let _ = window.set_position(LogicalPosition::new(area.x, area.y));
}

fn place_to_open(app: &AppHandle) -> Option<Place> {
    let displays = displays(app)?;
    let main = app.primary_monitor().ok().flatten().map(|monitor| {
        let work = monitor.work_area();
        area(work.position, work.size, monitor.scale_factor())
    });
    let screen = app.state::<Screen>();
    screen.state().placement.opens_at(&displays, main)
}

/// 利用者が動かしていたら、位置と大きさを保存する。監視のたびに呼ぶ。
pub fn observe_place(app: &AppHandle) {
    on_main(app, |app| {
        let screen = app.state::<Screen>();
        if let Some(place) = shown_place(app) {
            screen.state().placement.observe(place, Instant::now());
        }
    });
}

/// 閉じるか終了する直前に、今の位置と大きさで決める。
pub fn accept_place(window: &Window) {
    if let Some(place) = place(window) {
        let screen = window.state::<Screen>();
        screen.state().placement.accept(place);
    }
}

/// 終了する直前に呼ぶ。
pub fn exit(app: &AppHandle) {
    if let Some(place) = shown_place(app) {
        app.state::<Screen>().state().placement.accept(place);
    }
}

/// ディスプレイの抜き差しで OS が動かした位置を、利用者が決めたものと取り違えないようにする。
pub fn watch_displays(app: &AppHandle) {
    let app = app.clone();
    let on_change = move || {
        let screen = app.state::<Screen>();
        screen.state().placement.displays_changed(Instant::now());
        let app = app.clone();
        thread::spawn(move || {
            thread::sleep(SETTLE);
            on_main(&app, |app| {
                let place = shown_place(app);
                let screen = app.state::<Screen>();
                let placement = &mut screen.state().placement;
                if placement.is_due(Instant::now()) {
                    placement.start_from(place);
                }
            });
        });
    };
    #[cfg(target_os = "macos")]
    {
        // SAFETY: 通知の名前は AppKit の定数。
        let name = unsafe { objc2_app_kit::NSApplicationDidChangeScreenParametersNotification };
        crate::menu_icons::observe(name, move |_| on_change());
    }
    #[cfg(target_os = "linux")]
    if let Some(screen) = gtk::gdk::Screen::default() {
        screen.connect_monitors_changed(move |_| on_change());
    }
}

/// 出ている画面の、今の位置と大きさ。
fn shown_place(app: &AppHandle) -> Option<Place> {
    let is_shown = {
        let screen = app.state::<Screen>();
        let state = screen.state();
        state.closed.is_none() && !state.is_dying
    };
    let window = get(app).filter(|_| is_shown)?;
    place(&window.as_ref().window())
}

fn place(window: &Window) -> Option<Place> {
    // 全画面のときの大きさでは開き直さない。
    if window.is_fullscreen().unwrap_or(true) || window.is_minimized().unwrap_or(true) {
        return None;
    }
    let scale = window.scale_factor().ok()?;
    Some(Place {
        displays: displays(window.app_handle())?,
        window: area(position(window)?, size(window)?, scale),
        maximized: cfg!(target_os = "linux") && window.is_maximized().unwrap_or(false),
    })
}

/// つないでいるディスプレイの位置と大きさ。スリープ中などで1つもなければ `None`。
fn displays(app: &AppHandle) -> Option<Vec<Area>> {
    let monitors = app.available_monitors().ok()?;
    let mut displays: Vec<_> = monitors
        .iter()
        .map(|monitor| area(*monitor.position(), *monitor.size(), monitor.scale_factor()))
        .collect();
    displays.sort_unstable();
    (!displays.is_empty()).then_some(displays)
}

fn area(position: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) -> Area {
    let position = position.to_logical(scale);
    let size = size.to_logical(scale);
    Area {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    }
}

#[cfg(not(target_os = "linux"))]
fn position(window: &Window) -> Option<PhysicalPosition<i32>> {
    window.outer_position().ok()
}

#[cfg(not(target_os = "linux"))]
fn size(window: &Window) -> Option<PhysicalSize<u32>> {
    window.inner_size().ok()
}

// tao の `outer_position` と `inner_size` は、GTK がタイトルバーを描く環境では影と枠を含む。その値で
// 作り直すと、そのたびに左上へずれたり、大きくなったりする。

#[cfg(target_os = "linux")]
fn position(window: &Window) -> Option<PhysicalPosition<i32>> {
    use gtk::prelude::GtkWindowExt;
    let (x, y) = window.gtk_window().ok()?.position();
    let scale = window.scale_factor().ok()?;
    Some(LogicalPosition::new(x, y).to_physical(scale))
}

#[cfg(target_os = "linux")]
fn size(window: &Window) -> Option<PhysicalSize<u32>> {
    use gtk::prelude::GtkWindowExt;
    let (width, height) = window.gtk_window().ok()?.size();
    let scale = window.scale_factor().ok()?;
    Some(LogicalSize::new(width, height).to_physical(scale))
}

/// 全画面では閉じるなどのボタンが消えるので、ヘッダーの左の余白をなくす。
#[cfg(target_os = "macos")]
pub fn mark_fullscreen(window: &WebviewWindow) {
    let is_fullscreen = window.is_fullscreen().unwrap_or(false);
    let _ = window.eval(format!(
        "document.documentElement.classList.toggle('fullscreen', {is_fullscreen})"
    ));
}

fn on_main(app: &AppHandle, work: impl FnOnce(&AppHandle) + Send + 'static) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || work(&handle));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_unused_only_after_it_stays_closed_for_a_while() {
        let screen = Screen::default();
        let now = Instant::now();
        // 出している間は、いつまでも壊さない。
        assert!(!screen.is_unused(now + KEEP * 2));
        screen.state().closed = Some(now);
        assert!(!screen.is_unused(now + KEEP / 2));
        assert!(screen.is_unused(now + KEEP));
        screen.state().is_dying = true;
        assert!(!screen.is_unused(now + KEEP));
    }

    #[test]
    fn a_request_keeps_the_closed_window_and_starts_the_wait_again() {
        let screen = Screen::default();
        let closed = Instant::now();
        screen.state().closed = Some(closed);
        let (first, second) = (screen.keep(false), screen.keep(false));
        drop(first);
        assert!(!screen.is_unused(closed + KEEP * 2));
        drop(second);
        let answered = screen.state().closed.unwrap();
        assert!(answered > closed);
        assert!(!screen.is_unused(closed + KEEP));
        assert!(screen.is_unused(answered + KEEP));
        // 出している間に答えても、閉じたことにはならない。
        screen.state().closed = None;
        drop(screen.keep(false));
        assert_eq!(screen.state().closed, None);
    }

    #[test]
    fn a_window_stays_until_what_was_made_for_it_is_seen() {
        let screen = Screen::default();
        let work = screen.keep(true);
        let closed = Instant::now();
        screen.state().closed = Some(closed);
        drop(work);
        assert!(!screen.is_unused(closed + KEEP * 10));
        // 続けて別の頼みごとに答えても、残す。
        drop(screen.keep(false));
        assert!(!screen.is_unused(closed + KEEP * 10));
        // 開いて、また閉じた後。
        screen.state().closed = Some(closed);
        assert!(screen.is_unused(closed + KEEP));
    }
}
