//! トレイのメニューを、アイコンから広がるように開き、アイコンへ縮むように閉じる。
//!
//! メニューは標準の NSMenu のままで、キーボードや読み上げの操作も変わらない。変えるのは窓の見せ方
//! だけで、窓が見つからないか、OS が拡大縮小を受け付けなければ、標準どおりにすぐ開閉する。

use std::cell::RefCell;
use std::ffi::{CStr, c_int, c_void};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use block2::RcBlock;
use objc2::ffi::method_getTypeEncoding;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Bool, Imp, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSEvent, NSScreen, NSWindow, NSWorkspace};
use objc2_core_foundation::CGAffineTransform;
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};

/// 開くときの長さ（秒）
const OPEN: f64 = 0.38;
/// 閉じるときの長さ（秒）。標準のメニューが薄れて消えるまでの時間に合わせる
const CLOSE: f64 = 0.23;
/// 開き始めと閉じ終わりの大きさ
const SMALL: f64 = 0.12;
const FRAMES_PER_SECOND: f64 = 120.0;

#[derive(Default)]
struct State {
    /// 動かしている、または開いているメニューの窓
    stage: Option<Stage>,
    /// 開き始めたメニューの窓が現れるのを待っている
    waiting: bool,
    timer: Option<Retained<NSTimer>>,
}

/// メインスレッドだけで使う。
#[derive(Clone, Default)]
pub struct MenuMotion(Rc<RefCell<State>>);

impl MenuMotion {
    /// メニューが開き始めた。窓はこの後に現れる。
    pub fn open(&self) {
        self.finish();
        let reduced = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        self.0.borrow_mut().waiting = !reduced;
    }

    /// 窓が現れる直前に呼ぶ。後から動かすと、一瞬だけ元の大きさで見える。
    pub fn appear(&self, window: Retained<NSWindow>) {
        let is_menu = window
            .class()
            .name()
            .to_bytes()
            .ends_with(b"NSPopupMenuWindow");
        if !is_menu || !std::mem::take(&mut self.0.borrow_mut().waiting) {
            return;
        }
        fade_on_every_close(window.class());
        if let Some(stage) = Stage::new(window) {
            self.play(stage, true);
        }
    }

    /// メニューが閉じ始めた。標準の動きで薄れて消えるまでの間に、大きさを縮める。
    pub fn close(&self) {
        let stage = self.0.borrow_mut().stage.take();
        if let Some(stage) = stage {
            IS_CLOSING.store(true, Ordering::Relaxed);
            self.play(stage, false);
        }
    }

    /// メニューが閉じ終わった。同じ窓はほかのメニューにも使われるので、元の大きさに戻す。
    pub fn finish(&self) {
        IS_CLOSING.store(false, Ordering::Relaxed);
        self.stop_timer();
        let stage = self.0.borrow_mut().stage.take();
        if let Some(mut stage) = stage {
            stage.resize(1.0);
        }
    }

    fn play(&self, mut stage: Stage, opens: bool) {
        self.stop_timer();
        let first = stage.size;
        if opens {
            stage.fade_in(first);
            stage.resize(first);
        }
        self.0.borrow_mut().stage = Some(stage);
        let motion = self.clone();
        let started = Instant::now();
        let frame = RcBlock::new(move |_: NonNull<NSTimer>| {
            // 終わりにタイマーを止めると、このブロックも片付けられる。先に写しを取る。
            let motion = motion.clone();
            let length = if opens { OPEN } else { CLOSE };
            let time = (started.elapsed().as_secs_f64() / length).min(1.0);
            if let Some(stage) = &mut motion.0.borrow_mut().stage {
                // 開くときは勢いよく広がって静かに止まり、閉じるときは静かに動き出して縮む。
                if opens {
                    let size = 1.0 - (1.0 - time).powi(4);
                    stage.fade_in(size);
                    stage.resize(size);
                } else {
                    stage.resize(first * (1.0 - time.powi(2) * (3.0 - 2.0 * time)));
                }
            }
            if time >= 1.0 {
                motion.stop_timer();
            }
        });
        // SAFETY: タイマーはメインの実行ループで動く。
        unsafe {
            let timer =
                NSTimer::timerWithTimeInterval_repeats_block(1.0 / FRAMES_PER_SECOND, true, &frame);
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            self.0.borrow_mut().timer = Some(timer);
        }
    }

    fn stop_timer(&self) {
        let timer = self.0.borrow_mut().timer.take();
        if let Some(timer) = timer {
            timer.invalidate();
        }
    }
}

/// 縮めている途中か。この間に閉じる窓は、いつも薄れて消えるようにする。
static IS_CLOSING: AtomicBool = AtomicBool::new(false);

/// 標準のメニューは、Esc などでは薄れて消えるが、外側を押すとすぐに消える。どちらでも同じ動きにする。
fn fade_on_every_close(class: &AnyClass) {
    type Close = unsafe extern "C-unwind" fn(&NSWindow, Sel, Bool, *const c_void);
    static ORIGINAL: OnceLock<Close> = OnceLock::new();
    unsafe extern "C-unwind" fn close(
        window: &NSWindow,
        selector: Sel,
        animated: Bool,
        completion: *const c_void,
    ) {
        let animated = animated.as_bool() || IS_CLOSING.load(Ordering::Relaxed);
        if let Some(original) = ORIGINAL.get() {
            // SAFETY: 受け取った引数を、そのまま元のメソッドに渡す。
            unsafe { original(window, selector, Bool::new(animated), completion) };
        }
    }

    // 公開されていないメソッドなので、形が変わっていたら触らない。外側を押すとすぐ消えるだけで済む。
    let name = sel!(closeAnimated:completion:);
    let Some(method) = class.instance_method(name) else {
        return;
    };
    // SAFETY: メソッドの型の表記は、NUL で終わる文字列。
    let types = unsafe { CStr::from_ptr(method_getTypeEncoding(method)) };
    if ORIGINAL.get().is_some() || !is_close(types) {
        return;
    }
    // SAFETY: 引数と戻り値の形は、上で確かめた。
    unsafe {
        let original = std::mem::transmute::<Imp, Close>(method.implementation());
        if ORIGINAL.set(original).is_ok() {
            method.set_implementation(std::mem::transmute::<Close, Imp>(close));
        }
    }
}

/// 真偽値とブロックを受け取り、何も返さないメソッドか。数字は引数の位置なので見ない。
fn is_close(types: &CStr) -> bool {
    let is_kind = |byte: &u8| !byte.is_ascii_digit();
    let kinds: Vec<_> = types.to_bytes().iter().copied().filter(is_kind).collect();
    [&b"v@:B@?"[..], b"v@:c@?"].contains(&&kinds[..])
}

/// 動かすメニューの窓と、広がる起点。座標は、最初の画面の左上から数える。
struct Stage {
    window: Retained<NSWindow>,
    from: f64,
    top: f64,
    screen: f64,
    /// 0（アイコンの大きさ）から 1（元の大きさ）まで
    size: f64,
    set: SetTransform,
    connection: c_int,
}

type MainConnection = unsafe extern "C" fn() -> c_int;
type SetTransform = unsafe extern "C" fn(c_int, u32, CGAffineTransform) -> c_int;

impl Stage {
    fn new(window: Retained<NSWindow>) -> Option<Self> {
        // 公開されていない関数なので、なければ動きを付けない。
        let (main, set) = (
            find(c"CGSMainConnectionID")?,
            find(c"CGSSetWindowTransform")?,
        );
        // SAFETY: 名前から見つけた関数の型は、長く変わっていない。
        let (main, set) = unsafe {
            (
                std::mem::transmute::<*mut c_void, MainConnection>(main),
                std::mem::transmute::<*mut c_void, SetTransform>(set),
            )
        };
        let screens = NSScreen::screens(MainThreadMarker::new()?);
        let screen = screens.firstObject()?.frame().size.height;
        let (left, top, width) = place(&window, screen);
        // 押したアイコンの位置から広げる。キーボードで開いたときは、左の端に近い所からにする。
        let mouse = NSEvent::mouseLocation().x;
        let from = if (left..=left + width).contains(&mouse) {
            mouse
        } else {
            left + 20.0
        };
        Some(Self {
            from,
            top,
            screen,
            size: 0.0,
            set,
            // SAFETY: 引数のない関数。
            connection: unsafe { main() },
            window,
        })
    }

    fn fade_in(&self, size: f64) {
        self.window.setAlphaValue((size * 1.6).min(1.0));
    }

    fn resize(&mut self, size: f64) {
        self.size = size;
        let scale = SMALL + (1.0 - SMALL) * size;
        self.scale(&self.window, scale);
        // macOS 26 からは、背景と中身と影を子の窓が描いている。
        for child in self.window.childWindows().iter().flatten() {
            self.scale(&child, scale);
        }
    }

    fn scale(&self, window: &NSWindow, scale: f64) {
        let Ok(number) = u32::try_from(window.windowNumber()) else {
            return;
        };
        let (left, top, _) = place(window, self.screen);
        // 画面の点を窓の中の点に移す変換。起点は動かない。
        let transform = CGAffineTransform {
            a: 1.0 / scale,
            b: 0.0,
            c: 0.0,
            d: 1.0 / scale,
            tx: self.from - left - self.from / scale,
            ty: self.top - top - self.top / scale,
        };
        // SAFETY: このアプリの窓だけを変える。失敗すれば元の大きさのままになる。
        unsafe { (self.set)(self.connection, number, transform) };
    }
}

/// 窓の左端、上端、幅
fn place(window: &NSWindow, screen: f64) -> (f64, f64, f64) {
    let frame = window.frame();
    let top = screen - (frame.origin.y + frame.size.height);
    (frame.origin.x, top, frame.size.width)
}

fn find(name: &CStr) -> Option<*mut c_void> {
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }
    /// 読み込み済みのすべてのライブラリから探す
    const RTLD_DEFAULT: *mut c_void = -2_isize as *mut c_void;
    // SAFETY: 名前は NUL で終わる文字列。
    let found = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
    (!found.is_null()).then_some(found)
}
