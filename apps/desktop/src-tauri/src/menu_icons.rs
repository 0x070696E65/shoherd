//! トレイのメニューのアイコンを表示し、開いている間だけ進行中のアイコンを回す。
//!
//! Tauri からの変更は、メニューを閉じるまで反映されないことがある。そのため AppKit を直接使う。
//! Linux ではメニューが開いたことを知る方法がないので、止まった絵のままにする。

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{AnyThread, msg_send, sel};
use objc2_app_kit::{
    NSImage, NSMenu, NSMenuDidAddItemNotification, NSMenuDidBeginTrackingNotification,
    NSMenuDidEndTrackingNotification, NSWorkspace,
};
use objc2_foundation::{
    NSData, NSNotification, NSNotificationCenter, NSNotificationName, NSRunLoop,
    NSRunLoopCommonModes, NSSize, NSTimer,
};

macro_rules! frames {
    ($($number:literal),*) => {
        [$(include_bytes!(concat!("../icons/status/spin/", $number, ".png")).as_slice()),*]
    };
}
/// `scripts/tray-status-icons.ts` で作る。1秒で1回転する
const FRAMES: [&[u8]; 12] = frames!(
    "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11"
);
/// メニューの項目の画像の大きさ。ほかのアイコンと揃える
const SIZE: f64 = 18.0;

/// メインスレッドで呼ぶ。`spinning` は、回す項目のメニューでの位置と文字。
pub fn start(spinning: Arc<Mutex<Vec<(usize, String)>>>) {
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
    observe(began, move |notification| {
        stop_before();
        let reduced = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let Some(menu) = menu_of(notification).filter(|_| !reduced && !frames.is_empty()) else {
            return;
        };
        let (spinning, frames, frame) = (spinning.clone(), frames.clone(), Cell::new(0));
        let turn = RcBlock::new(move |_: NonNull<NSTimer>| {
            frame.set((frame.get() + 1) % frames.len());
            let spinning = spinning.lock().unwrap_or_else(PoisonError::into_inner);
            for (index, title) in spinning.iter() {
                let at = isize::try_from(*index).unwrap_or(isize::MAX);
                let item = (at < menu.numberOfItems()).then(|| menu.itemAtIndex(at));
                // ほかのメニューや、並びが変わる途中の項目には触れない。
                let item = item.flatten();
                if let Some(item) = item.filter(|item| item.title().to_string() == *title) {
                    item.setImage(Some(&frames[frame.get()]));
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
    observe(ended, move |_| stop());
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

/// このアプリのどのメニューで起きても呼ぶ。アプリが終わるまで続ける。
fn observe(name: &NSNotificationName, action: impl Fn(&NSNotification) + 'static) {
    let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
        // SAFETY: 通知センターが渡すポインターは、呼び出しの間は有効。
        action(unsafe { notification.as_ref() });
    });
    // SAFETY: メニューの通知はメインスレッドで届く。ブロックは通知センターが保持する。
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(name),
            None,
            None,
            &block,
        );
    }
}
