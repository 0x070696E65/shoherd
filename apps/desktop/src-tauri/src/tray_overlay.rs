//! メニューバーのアイコンに、動く絵を重ねる。絵そのものは `tray_art.rs` が描く。
//!
//! ボタンの画像を差し替え続けると、macOS がメニューバー全体を作り直し、CPU を1割近く使う。
//! そこで画像は止まったまま残して隠し、同じ場所に重ねた層にだけ描く。
//!
//! 使っていない画面のメニューバーには、macOS がアイコンの写しを、層の動きを除いて出す。
//! 絵を見せる指定と画像を隠す指定は動きとして付け、写しには止まったアイコンが、ほかの
//! アイコンと同じ薄さで出るようにする。
//! Linux ではアイコンを変えるたびにファイルを書くことになるため、動かさない。

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearanceCustomization, NSColor, NSStatusBarButton, NSStatusItem, NSView,
    NSWindowOcclusionState, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSNumber, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer};
use objc2_quartz_core::{CABasicAnimation, CALayer, CAMediaTiming, CATransaction};
use shoherd_core::{IconDesign, Load};

use crate::tray_art::{Art, DesignArt, Scene, WaveArt};

/// スリープの後などに、1回で大きく進めない
const LONGEST_STEP: Duration = Duration::from_millis(100);
/// ボタンの横幅より十分に長い
const FAR: f64 = 10_000.0;

/// 重ねて動かすもの。
#[derive(Clone, PartialEq)]
pub struct Show {
    pub load: Load,
    /// `None` なら波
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

type Shared = Rc<RefCell<Overlay>>;

struct Animation {
    overlay: Shared,
    /// 動かしている間は描くため、止まるのを待つ間は外すためのもの
    timer: Retained<NSTimer>,
}

thread_local! {
    static ANIMATION: RefCell<Option<Animation>> = const { RefCell::new(None) };
}

/// 止まったアイコンを出した後に、メインスレッドで呼ぶ。`None` なら止める。
///
/// 動いている途中で呼ぶと、続きから滑らかに変わる。止めるときは、止まったアイコンと同じ姿勢に
/// なるまで待つ。決まりは `specs/TrayMotion.tla` に書く。
pub fn show(item: &NSStatusItem, show: Option<Show>) {
    ANIMATION.with_borrow_mut(|animation| {
        let running = animation.take().map(|running| {
            running.timer.invalidate();
            running.overlay
        });
        *animation = match show {
            Some(show) => start(item, running, show),
            None => running.and_then(stop),
        };
    });
}

fn start(item: &NSStatusItem, running: Option<Shared>, show: Show) -> Option<Animation> {
    let load = show.load;
    let overlay = if let Some(overlay) = running {
        overlay.borrow_mut().change(show);
        overlay
    } else {
        Rc::new(RefCell::new(Overlay::on(item, show)?))
    };
    overlay.borrow_mut().draw();
    let interval = 1.0 / overlay.borrow().art.frame_rate(load);
    let drawn = overlay.clone();
    let timer = timer(interval, true, move || drawn.borrow_mut().draw());
    Some(Animation { overlay, timer })
}

fn stop(overlay: Shared) -> Option<Animation> {
    let Some(rest) = overlay.borrow().art.until_still() else {
        overlay.borrow().remove();
        return None;
    };
    let timer = timer(rest.as_secs_f64(), false, || {
        if let Some(ended) = ANIMATION.take() {
            ended.overlay.borrow().remove();
        }
    });
    Some(Animation { overlay, timer })
}

fn timer(interval: f64, repeats: bool, run: impl Fn() + 'static) -> Retained<NSTimer> {
    let block = RcBlock::new(move |_: NonNull<NSTimer>| run());
    // SAFETY: タイマーはメインスレッドの実行ループで動き、ブロックもそこだけで使う。
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(interval, repeats, &block);
        // 既定のモードでは、メニューを開いている間は動かない。
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        timer
    }
}

/// 描けない設計図なら、波にする。
fn art(show: &Show) -> Box<dyn Art> {
    let drawn = show.icon.as_deref().and_then(DesignArt::new);
    drawn.map_or_else(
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
        // 動きがなければ、ボタンをすべて見せる。
        window.setFrame(CGRect::new(
            CGPoint::new(-FAR / 2.0, 0.0),
            CGSize::new(FAR, FAR),
        ));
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
            self.art.pause();
            return;
        };
        if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
            self.remove();
            return;
        }
        at_once(|| {
            self.art.advance(self.show.load, elapsed.as_secs_f64());
            self.place();
            let scene = Scene {
                color: self.color(),
                size: self.art.layer().bounds().size.height,
                scale: window.backingScaleFactor(),
                is_flipped: self.parent.isFlipped(),
                is_changed: std::mem::take(&mut self.is_stale),
            };
            self.art.paint(&scene);
        });
    }

    /// 止まったアイコンと同じく、メニューバーの明暗に合わせる。濃さは、macOS が描いた
    /// アイコンを測った値。違うと、動き始めと止まるときに明るさが変わって見える。
    fn color(&self) -> Retained<NSColor> {
        let appearance = self.button.effectiveAppearance().name().to_string();
        let (white, alpha) = if appearance.contains("Dark") {
            (1.0, 0.9)
        } else {
            (0.0, 0.85)
        };
        NSColor::colorWithWhite_alpha(white, alpha)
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
            root.setOpacity(0.0);
            hold(root, "opacity", 1.0);
            above.addSublayer(root);
            // SAFETY: `window` は、このボタンの層にだけ使う。
            unsafe { layer.setMask(Some(&self.window)) };
        }
        let icon = cell.imageRectForBounds(bounds);
        root.setFrame(self.button.convertRect_toView(icon, Some(&self.parent)));
        let right = icon.origin.x + icon.size.width;
        hold(&self.window, "position.x", right + FAR / 2.0);
        (self.placed_in, self.is_stale) = (bounds, true);
    }

    /// 重ねた層を外し、止まったアイコンを見せる。
    fn remove(&self) {
        at_once(|| {
            self.art.layer().removeFromSuperlayer();
            if let Some(layer) = self.button.layer() {
                // SAFETY: 外すだけなので、ほかの層に影響しない。
                unsafe { layer.setMask(None) };
            }
        });
    }
}

/// 使っている画面でだけ、`key` を `value` にする。使っていない画面の写しでは、元の値になる。
fn hold(layer: &CALayer, key: &str, value: f64) {
    let (key, value) = (NSString::from_str(key), NSNumber::new_f64(value));
    let animation = CABasicAnimation::animationWithKeyPath(Some(&key));
    // SAFETY: `opacity` と `position.x` の値は数値。
    unsafe {
        animation.setFromValue(Some(&value));
        animation.setToValue(Some(&value));
    }
    animation.setDuration(1.0);
    animation.setRepeatCount(f32::INFINITY);
    animation.setRemovedOnCompletion(false);
    layer.addAnimation_forKey(&animation, Some(&key));
}

/// 変えた値へ、自動で動きが付かないようにする。
fn at_once(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}
