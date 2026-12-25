//! 画面。閉じた後しばらくしたら壊してメモリを手放し、次に開くときに作り直す。
//!
//! 画面は WebKit の別プロセスが描き、隠しただけでは 100 MB 前後を持ち続ける。監視とトレイは画面が
//! なくても動くので、使わない間はその分を空ける。
//!
//! 決まりは `specs/Window.tla` に書く。ウィンドウを触るのはメインスレッドだけにする。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::{AppHandle, Manager, WebviewWindow, WebviewWindowBuilder, Window};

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
    /// 最後に閉じたときの位置と大きさ
    frame: Option<Frame>,
}

#[derive(Clone, Copy)]
struct Frame {
    position: (f64, f64),
    size: (f64, f64),
    /// macOS では、大きさから決まるので使わない
    is_maximized: bool,
}

impl Frame {
    /// 上の端の中央が、`position` から `size` の広さの中にあるか。
    fn starts_in(self, position: (f64, f64), size: (f64, f64)) -> bool {
        let (x, y) = (self.position.0 + self.size.0 / 2.0, self.position.1);
        (position.0..position.0 + size.0).contains(&x)
            && (position.1..position.1 + size.1).contains(&y)
    }
}

impl Screen {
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
        {
            let mut state = screen.state();
            if state.is_dying {
                state.is_wanted = true;
                return;
            }
            state.closed = None;
        }
        let window = match get(app).map_or_else(|| create(app), Ok) {
            Ok(window) => window,
            Err(error) => {
                eprintln!("画面を作れませんでした: {error}");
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
    });
}

/// 隠す。壊すのは、しばらく使われなかった後。
pub fn close(window: &Window) {
    // Linux では、隠した後の位置が分からない。
    let frame = frame(window);
    let _ = window.hide();
    let screen = window.state::<Screen>();
    let mut state = screen.state();
    state.closed = Some(Instant::now());
    state.frame = frame.or(state.frame);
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

fn create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let screen = app.state::<Screen>();
    let frame = screen.state().frame;
    let mut builder = WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?;
    if let Some(frame) = frame {
        builder = builder
            .inner_size(frame.size.0, frame.size.1)
            .maximized(frame.is_maximized);
        if is_on_screen(app, frame) {
            builder = builder.position(frame.position.0, frame.position.1);
        }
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
    let held = std::mem::take(&mut screen.state().held);
    for script in held {
        let _ = window.eval(script);
    }
    Ok(window)
}

/// 閉じている間に外した画面の位置では、開き直さない。
fn is_on_screen(app: &AppHandle, frame: Frame) -> bool {
    app.available_monitors().is_ok_and(|monitors| {
        monitors.iter().any(|monitor| {
            let start = monitor.position().to_logical(monitor.scale_factor());
            let size = monitor.size().to_logical(monitor.scale_factor());
            frame.starts_in((start.x, start.y), (size.width, size.height))
        })
    })
}

fn frame(window: &Window) -> Option<Frame> {
    // 全画面のときの大きさでは開き直さない。
    if window.is_fullscreen().unwrap_or(true) {
        return None;
    }
    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical(scale);
    Some(Frame {
        position: (position.x, position.y),
        size: size(window, scale)?,
        is_maximized: cfg!(target_os = "linux") && window.is_maximized().unwrap_or(false),
    })
}

#[cfg(not(target_os = "linux"))]
fn size(window: &Window, scale: f64) -> Option<(f64, f64)> {
    let size = window.inner_size().ok()?.to_logical(scale);
    Some((size.width, size.height))
}

/// tao の `inner_size` は、GTK がタイトルバーを描く環境では影と枠を含むことがある。その値で作り直すと、
/// そのたびに大きくなる。
#[cfg(target_os = "linux")]
fn size(window: &Window, _scale: f64) -> Option<(f64, f64)> {
    use gtk::prelude::GtkWindowExt;
    let (width, height) = window.gtk_window().ok()?.size();
    Some((width.into(), height.into()))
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

    #[test]
    fn a_window_returns_only_to_a_display_that_is_still_there() {
        let window = |x: f64, y: f64| Frame {
            position: (x, y),
            size: (1100.0, 760.0),
            is_maximized: false,
        };
        let (start, size) = ((0.0, 0.0), (1512.0, 982.0));
        assert!(window(474.0, 107.0).starts_in(start, size));
        assert!(!window(100.0, 1000.0).starts_in(start, size));
        // 左に置いた画面では、位置が負になる。
        assert!(!window(-1500.0, 100.0).starts_in(start, size));
        assert!(window(-1500.0, 100.0).starts_in((-1920.0, 0.0), (1920.0, 1080.0)));
    }
}
