//! トレイのメニューのアイコンを表示し、開いている間だけ進行中のアイコンを回す。
//!
//! Tauri からの変更は、メニューを閉じるまで反映されないことがある。そのため AppKit を直接使う。
//! Linux ではメニューが開いたことを知る方法がないので、止まった絵のままにする。

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{AnyThread, MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSBaselineOffsetAttributeName, NSColor, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSImage, NSMenu, NSMenuDidAddItemNotification,
    NSMenuDidBeginTrackingNotification, NSMenuDidEndTrackingNotification, NSStatusItem,
    NSWorkspace, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{
    NSData, NSMutableAttributedString, NSNotification, NSNotificationCenter, NSNotificationName,
    NSNumber, NSRange, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer,
};

use crate::menu_motion::MenuMotion;

macro_rules! frames {
    ($($number:literal),*) => {
        [$(include_bytes!(concat!("../icons/status/spin/", $number, ".png")).as_slice()),*]
    };
}
/// `scripts/tray-status-icons.ts` で作る。1秒で1回転する
const FRAMES: [&[u8]; 60] = frames!(
    "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14", "15",
    "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
    "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47",
    "48", "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59"
);
/// メニューの項目の画像の大きさ。ほかのアイコンと揃える
const SIZE: f64 = 18.0;

/// トレイのメニューに今出ている内容。
#[derive(Default)]
pub struct Shown {
    /// 先頭の項目の文字。ほかのメニューと見分けるために使う
    pub summary: String,
    /// アイコンを回す項目の、メニューでの位置と文字
    pub spinning: Vec<(usize, String)>,
}

/// メインスレッドで呼ぶ。`on_open` と `on_close` は、トレイのメニューを開閉したときに呼ぶ。
pub fn start(
    shown: Arc<Mutex<Shown>>,
    on_open: impl Fn() + 'static,
    on_close: impl Fn() + 'static,
) {
    let frames: Vec<_> = FRAMES.iter().filter_map(|png| image(png)).collect();
    let timer = Rc::new(RefCell::new(None::<Retained<NSTimer>>));
    let stop = {
        let timer = timer.clone();
        move || {
            if let Some(timer) = timer.take() {
                timer.invalidate();
            }
        }
    };

    // SAFETY: AppKit が定義している定数。
    let (added, began, ended) = unsafe {
        (
            NSMenuDidAddItemNotification,
            NSMenuDidBeginTrackingNotification,
            NSMenuDidEndTrackingNotification,
        )
    };
    observe(added, show_images);
    let stop_before = stop.clone();
    let is_tray = {
        let shown = shown.clone();
        move |menu: &NSMenu| {
            let first = (menu.numberOfItems() > 0).then(|| menu.itemAtIndex(0));
            let shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
            first
                .flatten()
                .is_some_and(|item| item.title().to_string() == shown.summary)
        }
    };
    let is_open = Rc::new(Cell::new(false));
    let was_open = is_open.clone();
    let motion = MenuMotion::default();
    let (opening, appearing, closing) = (motion.clone(), motion.clone(), motion.clone());
    observe(began, move |notification| {
        stop_before();
        if menu_of(notification).is_some_and(|menu| is_tray(&menu)) {
            is_open.set(true);
            opening.open();
            on_open();
        }
        let reduced = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let Some(menu) = menu_of(notification).filter(|_| !reduced && !frames.is_empty()) else {
            return;
        };
        let (shown, frames, opened_at) = (shown.clone(), frames.clone(), Instant::now());
        let turn = RcBlock::new(move |_: NonNull<NSTimer>| {
            // タイマーが遅れても速さが変わらないよう、時刻からコマを決める。
            let turned = opened_at.elapsed().as_secs_f64().fract();
            let frame = (turned * frames.len() as f64) as usize % frames.len();
            let shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
            for (index, title) in &shown.spinning {
                let at = isize::try_from(*index).unwrap_or(isize::MAX);
                let item = (at < menu.numberOfItems()).then(|| menu.itemAtIndex(at));
                // ほかのメニューや、並びが変わる途中の項目には触れない。
                let item = item.flatten();
                if let Some(item) = item.filter(|item| item.title().to_string() == *title) {
                    item.setImage(Some(&frames[frame]));
                }
            }
        });
        // SAFETY: タイマーはメインスレッドの実行ループで動き、ブロックもそこだけで使う。
        unsafe {
            let interval = 1.0 / FRAMES.len() as f64;
            let next = NSTimer::timerWithTimeInterval_repeats_block(interval, true, &turn);
            // 既定のモードでは、メニューを開いている間は動かない。
            NSRunLoop::mainRunLoop().addTimer_forMode(&next, NSRunLoopCommonModes);
            timer.replace(Some(next));
        }
    });
    // 次の2つは公開されていない通知。届かなくなっても、標準の開き方と閉じ方に戻るだけで済む。
    let appears = NSString::from_str("_NSWindowWillBecomeVisible");
    observe(&appears, move |notification| {
        if let Some(Ok(window)) = notification.object().map(|object| object.downcast()) {
            appearing.appear(window);
        }
    });
    let ending = NSString::from_str("NSMenuWillEndTrackingNotification");
    observe(&ending, move |_| closing.close());
    observe(ended, move |_| {
        stop();
        if was_open.replace(false) {
            motion.finish();
            on_close();
        }
    });
}

/// アイコンの横に、緑の印と件数を出す。0 なら消す。
pub fn show_count(item: &NSStatusItem, count: usize) {
    let Some(button) = MainThreadMarker::new().and_then(|thread| item.button(thread)) else {
        return;
    };
    if count == 0 {
        button.setTitle(&NSString::new());
        return;
    }
    // 件数の色は指定せず、メニューバーの明暗に合わせる。
    let text = NSMutableAttributedString::from_nsstring(&NSString::from_str(&format!("● {count}")));
    let dot = NSRange::new(0, 1);
    // SAFETY: 属性の名前と値の型は AppKit の決まりどおりで、範囲は文字の中にある。
    unsafe {
        let green = NSColor::systemGreenColor();
        text.addAttribute_value_range(NSForegroundColorAttributeName, &green, dot);
        let small = NSFont::systemFontOfSize(9.0);
        text.addAttribute_value_range(NSFontAttributeName, &small, dot);
        let baseline = NSNumber::new_f64(1.5);
        text.addAttribute_value_range(NSBaselineOffsetAttributeName, &baseline, dot);
        let normal = NSFont::menuBarFontOfSize(0.0);
        let rest = NSRange::new(1, text.length() - 1);
        text.addAttribute_value_range(NSFontAttributeName, &normal, rest);
    }
    button.setAttributedTitle(&text);
}

fn image(png: &[u8]) -> Option<Retained<NSImage>> {
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png))?;
    image.setSize(NSSize::new(SIZE, SIZE));
    Some(image)
}

fn menu_of(notification: &NSNotification) -> Option<Retained<NSMenu>> {
    notification.object()?.downcast::<NSMenu>().ok()
}

/// macOS 27 からは、指定しないとメニューの項目の画像が隠れる。
fn show_images(notification: &NSNotification) {
    const VISIBLE: isize = 1;
    let Some(menu) = menu_of(notification) else {
        return;
    };
    for item in &menu.itemArray() {
        if item.image().is_some() && item.respondsToSelector(sel!(setPreferredImageVisibility:)) {
            // SAFETY: このメソッドがあることを確かめた。引数は NSInteger の列挙型。
            let () = unsafe { msg_send![&*item, setPreferredImageVisibility: VISIBLE] };
        }
    }
}

/// アプリの中の知らせを受ける。アプリが終わるまで続ける。
pub fn observe(name: &NSNotificationName, action: impl Fn(&NSNotification) + 'static) {
    let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
        // SAFETY: 通知センターが渡すポインターは、呼び出しの間は有効。
        action(unsafe { notification.as_ref() });
    });
    // SAFETY: AppKit の通知はメインスレッドで届く。ブロックは通知センターが保持する。
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(name),
            None,
            None,
            &block,
        );
    }
}

/// 手前にあるアプリのバンドル ID を覚え、変わるたびに `on_change` を呼ぶ。メインスレッドで呼ぶ。
pub fn watch_frontmost(on_change: impl Fn() + 'static) -> Arc<Mutex<Option<String>>> {
    let current = || {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        Some(app.bundleIdentifier()?.to_string())
    };
    let front = Arc::new(Mutex::new(current()));
    let latest = front.clone();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        *latest.lock().unwrap_or_else(PoisonError::into_inner) = current();
        on_change();
    });
    // SAFETY: 通知の名前は AppKit の定数。ブロックは通知センターが保持する。
    unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                None,
                &block,
            );
    }
    front
}
