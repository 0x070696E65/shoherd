//! メニューバーのアイコンに、動く絵を重ねる。絵そのものは `tray_art.rs` が描く。
//!
//! ボタンの画像を差し替え続けると、macOS がメニューバー全体を作り直し、CPU を1割近く使う。
//! そこで画像は止まったまま残して隠し、同じ場所に重ねた層にだけ描く。隠れるのは使っている
//! 画面だけで、ほかの画面のメニューバーには、macOS が止まったアイコンの写しを出す。
//! Linux ではアイコンを変えるたびにファイルを書くことになるため、動かさない。

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use capataz_core::{Badge, IconDesign, MemoryLoad};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearanceCustomization, NSColor, NSStatusBarButton, NSStatusItem, NSView,
    NSWindowOcclusionState, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};
use objc2_quartz_core::{CALayer, CATransaction};

use crate::tray_art::{Art, CustomArt, Scene, WaveArt};

/// スリープの後などに、1回で大きく進めない
const LONGEST_STEP: Duration = Duration::from_millis(100);
/// ボタンの横幅より十分に長い
const FAR: f64 = 10_000.0;

/// 重ねて動かすもの。
#[derive(Clone, PartialEq)]
pub struct Show {
    pub load: MemoryLoad,
    pub badge: Option<Badge>,
    /// `None` なら標準の波
    pub icon: Option<Arc<IconDesign>>,
}

struct Overlay {
    button: Retained<NSStatusBarButton>,
    parent: Retained<NSView>,
    art: Box<dyn Art>,
    /// ボタンのうち見せる所。止まったアイコンを隠し、件数は残す
    window: Retained<CALayer>,
    show: Show,
    /// 場所か内容が変わり、合わせ直す必要がある
    is_stale: bool,
    /// 位置を決めたときの、ボタンの大きさ
    placed_in: CGRect,
    drawn_at: Instant,
}

struct Animation {
    overlay: Rc<RefCell<Overlay>>,
    timer: Retained<NSTimer>,
}

thread_local! {
    static ANIMATION: RefCell<Option<Animation>> = const { RefCell::new(None) };
}

/// 1秒に描く回数。速いほど増やし、1回に動く幅を小さく保つ。
fn frame_rate(load: MemoryLoad) -> f64 {
    match load {
        MemoryLoad::Calm | MemoryLoad::Light => 15.0,
        MemoryLoad::Moderate => 24.0,
        MemoryLoad::Heavy => 30.0,
        MemoryLoad::Extreme => 40.0,
    }
}

/// 止まったアイコンを出した後に、メインスレッドで呼ぶ。`None` なら止める。
///
/// 動いている途中で呼ぶと、続きから滑らかに変わる。
pub fn show(item: &NSStatusItem, show: Option<Show>) {
    ANIMATION.with_borrow_mut(|animation| {
        let running = animation.take().map(|running| {
            running.timer.invalidate();
            running.overlay
        });
        let Some(show) = show else {
            if let Some(overlay) = running {
                overlay.borrow().remove();
            }
            return;
        };
        let interval = 1.0 / frame_rate(show.load);
        let overlay = match running {
            Some(overlay) => {
                overlay.borrow_mut().change(show);
                overlay
            }
            None => match Overlay::on(item, show) {
                Some(overlay) => Rc::new(RefCell::new(overlay)),
                None => return,
            },
        };
        overlay.borrow_mut().draw();
        let timer = run(overlay.clone(), interval);
        *animation = Some(Animation { overlay, timer });
    });
}

fn run(overlay: Rc<RefCell<Overlay>>, interval: f64) -> Retained<NSTimer> {
    let draw = RcBlock::new(move |_: NonNull<NSTimer>| overlay.borrow_mut().draw());
    // SAFETY: タイマーはメインスレッドの実行ループで動き、ブロックもそこだけで使う。
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(interval, true, &draw);
        // 既定のモードでは、メニューを開いている間は動かない。
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        timer
    }
}

/// 描けない設計図なら、標準の波にする。
fn art(show: &Show) -> Box<dyn Art> {
    let custom = show.icon.as_deref().and_then(CustomArt::new);
    custom.map_or_else(
        || Box::new(WaveArt::new()) as Box<dyn Art>,
        |art| Box::new(art),
    )
}

impl Overlay {
    /// 層を重ねられなければ `None`。止まったアイコンのままになる。
    fn on(item: &NSStatusItem, show: Show) -> Option<Self> {
        let button = item.button(MainThreadMarker::new()?)?;
        // SAFETY: 親は、アイコンがメニューバーにある間は有効。
        let parent = unsafe { button.superview() }?;
        parent.setWantsLayer(true);
        button.setWantsLayer(true);
        button.layer().and(parent.layer())?;
        let window = CALayer::new();
        window.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
        Some(Self {
            button,
            parent,
            art: art(&show),
            window,
            show,
            is_stale: true,
            placed_in: CGRect::ZERO,
            drawn_at: Instant::now(),
        })
    }

    fn change(&mut self, show: Show) {
        if self.show.icon != show.icon {
            self.art.layer().removeFromSuperlayer();
            self.art = art(&show);
        }
        self.show = show;
        self.is_stale = true;
    }

    fn draw(&mut self) {
        let elapsed = self.drawn_at.elapsed().min(LONGEST_STEP);
        self.drawn_at = Instant::now();
        // 全画面のアプリに隠れている間や、画面が消えている間は描かない。
        let window = self.button.window();
        let visible = NSWindowOcclusionState::Visible;
        let Some(window) = window.filter(|window| window.occlusionState().contains(visible)) else {
            return;
        };
        // 変えた値へ、自動で動きが付かないようにする。
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
            self.remove();
        } else {
            self.art.advance(self.show.load, elapsed.as_secs_f64());
            self.place();
            let scene = Scene {
                color: self.color(),
                badge: self.show.badge,
                size: self.art.layer().bounds().size.height,
                scale: window.backingScaleFactor(),
                is_flipped: self.parent.isFlipped(),
                is_changed: std::mem::take(&mut self.is_stale),
            };
            self.art.paint(&scene);
        }
        CATransaction::commit();
    }

    /// 止まったアイコンと同じ色。印がなければ、メニューバーの明暗に合わせる。
    fn color(&self) -> Retained<NSColor> {
        if let Some(badge) = self.show.badge {
            let [red, green, blue] = badge.color().map(|value| f64::from(value) / 255.0);
            return NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0);
        }
        let appearance = self.button.effectiveAppearance().name().to_string();
        if appearance.contains("Dark") {
            NSColor::whiteColor()
        } else {
            NSColor::blackColor()
        }
    }

    /// 件数が付いたり消えたりすると、アイコンの場所が変わる。調べるのは重いので、
    /// 内容が変わったときと、ボタンの大きさが変わったときだけにする。
    fn place(&mut self) {
        let bounds = self.button.bounds();
        let root = self.art.layer();
        let is_placed = root.superlayer().is_some();
        if is_placed && !self.is_stale && bounds == self.placed_in {
            return;
        }
        let (Some(layer), Some(above)) = (self.button.layer(), self.parent.layer()) else {
            return;
        };
        let Some(cell) = self.button.cell() else {
            return;
        };
        if !is_placed {
            above.addSublayer(root);
            // SAFETY: `window` は、このボタンの層にだけ使う。
            unsafe { layer.setMask(Some(&self.window)) };
        }
        let icon = cell.imageRectForBounds(bounds);
        root.setFrame(self.button.convertRect_toView(icon, Some(&self.parent)));
        let right = CGPoint::new(icon.origin.x + icon.size.width, 0.0);
        self.window
            .setFrame(CGRect::new(right, CGSize::new(FAR, FAR)));
        (self.placed_in, self.is_stale) = (bounds, true);
    }

    /// 重ねた層を外し、止まったアイコンを見せる。
    fn remove(&self) {
        self.art.layer().removeFromSuperlayer();
        if let Some(layer) = self.button.layer() {
            // SAFETY: 外すだけなので、ほかの層に影響しない。
            unsafe { layer.setMask(None) };
        }
    }
}
