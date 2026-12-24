//! メニューバーのアイコンの波を動かす。形は `wave.rs` が決める。
//!
//! ボタンの画像を差し替え続けると、macOS がメニューバー全体を作り直し、CPU を1割近く使う。
//! そこで画像は止まったまま残して隠し、同じ場所に重ねた層にだけ波を描く。隠れるのは使っている
//! 画面だけで、ほかの画面のメニューバーには、macOS が止まったアイコンの写しを出す。
//! Linux ではアイコンを変えるたびにファイルを書くことになるため、動かさない。

use std::cell::RefCell;
use std::ptr::{NonNull, null};
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use capataz_core::MemoryLoad;
use capataz_service::TrayState;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearanceCustomization, NSColor, NSStatusBarButton, NSStatusItem, NSView,
    NSWindowOcclusionState, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};
use objc2_quartz_core::{
    CALayer, CAShapeLayer, CATransaction, kCAFillRuleEvenOdd, kCALineCapRound, kCALineJoinRound,
};

use crate::wave::{SIDE, Wave, frame_rate};

const LINE_WIDTH: f64 = 3.6;
/// 波と重なっても見分けられるよう、印の周りを空ける。印に対する大きさ
const BADGE_GAP: f64 = 1.35;
/// スリープの後などに、1回で大きく進めない
const LONGEST_STEP: Duration = Duration::from_millis(100);
/// ボタンの横幅より十分に長い
const FAR: f64 = 10_000.0;

struct Overlay {
    button: Retained<NSStatusBarButton>,
    parent: Retained<NSView>,
    /// 波と印をまとめる。止まったアイコンと同じ場所に置く
    root: Retained<CALayer>,
    line: Retained<CAShapeLayer>,
    /// 警告と衝突のときに、右上に付ける印
    badge: Retained<CAShapeLayer>,
    /// 印の周りで、波を切り抜く形
    cut: Retained<CAShapeLayer>,
    /// ボタンのうち見せる所。止まったアイコンを隠し、件数は残す
    window: Retained<CALayer>,
    wave: Wave,
    state: TrayState,
    load: MemoryLoad,
    /// 状態か大きさが変わり、色と印を塗り直す必要がある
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

/// 止まったアイコンを出した後に、メインスレッドで呼ぶ。動いている途中なら、続きから滑らかに変わる。
pub fn show(item: &NSStatusItem, state: TrayState, load: MemoryLoad) {
    ANIMATION.with_borrow_mut(|animation| {
        let running = animation.take();
        if let Some(running) = &running {
            running.timer.invalidate();
        }
        if state == TrayState::Paused || load == MemoryLoad::Calm {
            if let Some(running) = running {
                running.overlay.borrow().remove();
            }
            return;
        }
        let overlay = running.map(|running| running.overlay);
        let Some(overlay) = overlay.or_else(|| Some(Rc::new(RefCell::new(Overlay::on(item)?))))
        else {
            return;
        };
        {
            let mut overlay = overlay.borrow_mut();
            (overlay.state, overlay.load, overlay.is_stale) = (state, load, true);
            overlay.draw();
        }
        let timer = run(overlay.clone(), 1.0 / frame_rate(load));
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

impl Overlay {
    /// 層を重ねられなければ `None`。止まったアイコンのままになる。
    fn on(item: &NSStatusItem) -> Option<Self> {
        let button = item.button(MainThreadMarker::new()?)?;
        // SAFETY: 親は、アイコンがメニューバーにある間は有効。
        let parent = unsafe { button.superview() }?;
        parent.setWantsLayer(true);
        button.setWantsLayer(true);
        button.layer().and(parent.layer())?;

        let (root, line, badge) = (CALayer::new(), CAShapeLayer::new(), CAShapeLayer::new());
        let cut = CAShapeLayer::new();
        line.setFillColor(None);
        // SAFETY: QuartzCore が定義している定数。
        unsafe {
            line.setLineCap(kCALineCapRound);
            line.setLineJoin(kCALineJoinRound);
            cut.setFillRule(kCAFillRuleEvenOdd);
        }
        root.addSublayer(&line);
        root.addSublayer(&badge);
        let window = CALayer::new();
        window.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
        Some(Self {
            button,
            parent,
            root,
            line,
            badge,
            cut,
            window,
            wave: Wave::new(),
            state: TrayState::Normal,
            load: MemoryLoad::Calm,
            is_stale: true,
            placed_in: CGRect::ZERO,
            drawn_at: Instant::now(),
        })
    }

    fn draw(&mut self) {
        let elapsed = self.drawn_at.elapsed().min(LONGEST_STEP);
        self.drawn_at = Instant::now();
        // 全画面のアプリに隠れている間や、画面が消えている間は描かない。
        let window = self.button.window();
        let visible = NSWindowOcclusionState::Visible;
        if !window.is_some_and(|window| window.occlusionState().contains(visible)) {
            return;
        }
        // 変えた値へ、自動で動きが付かないようにする。
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
            self.remove();
        } else {
            self.wave.advance(self.load, elapsed.as_secs_f64());
            self.place();
            self.paint();
        }
        CATransaction::commit();
    }

    /// 件数が付いたり消えたりすると、アイコンの場所が変わる。調べるのは重いので、
    /// 内容が変わったときと、ボタンの大きさが変わったときだけにする。
    fn place(&mut self) {
        let bounds = self.button.bounds();
        let is_placed = self.root.superlayer().is_some();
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
            above.addSublayer(&self.root);
            // SAFETY: `window` は、ほかの層の一部になっていない。
            unsafe { layer.setMask(Some(&self.window)) };
        }
        let icon = cell.imageRectForBounds(bounds);
        let frame = self.button.convertRect_toView(icon, Some(&self.parent));
        self.root.setFrame(frame);
        let right = CGPoint::new(icon.origin.x + icon.size.width, 0.0);
        self.window
            .setFrame(CGRect::new(right, CGSize::new(FAR, FAR)));
        (self.placed_in, self.is_stale) = (bounds, true);
    }

    fn paint(&mut self) {
        let is_flipped = self.parent.isFlipped();
        let zoom = self.root.bounds().size.height / SIDE;
        if std::mem::take(&mut self.is_stale) {
            self.paint_badge(zoom, is_flipped);
        }
        let color = match self.state {
            TrayState::Warning => WARNING,
            TrayState::Conflict => CONFLICT,
            // 止まったアイコンと同じく、メニューバーの明暗に合わせる。
            TrayState::Normal | TrayState::Paused => {
                let appearance = self.button.effectiveAppearance().name().to_string();
                [if appearance.contains("Dark") {
                    1.0
                } else {
                    0.0
                }; 3]
            }
        };
        let [red, green, blue] = color;
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0).CGColor();
        self.line.setStrokeColor(Some(&color));
        self.badge.setFillColor(Some(&color));
        let path = CGMutablePath::new();
        add_lines(&path, &self.wave.points(), zoom, is_flipped);
        self.line.setPath(Some(&path));
    }

    fn paint_badge(&self, zoom: f64, is_flipped: bool) {
        let window = self.button.window();
        let scale = window.map_or(2.0, |window| window.backingScaleFactor());
        for layer in [&self.line, &self.badge, &self.cut] {
            layer.setContentsScale(scale);
        }
        self.line.setLineWidth(LINE_WIDTH * zoom);
        let Some(shape) = badge_shape(self.state) else {
            self.badge.setPath(None);
            // SAFETY: 外すだけなので、ほかの層に影響しない。
            unsafe { self.line.setMask(None) };
            return;
        };
        let path = CGMutablePath::new();
        add_lines(&path, &shape, zoom, is_flipped);
        self.badge.setPath(Some(&path));

        let path = CGMutablePath::new();
        let whole = [(0.0, 0.0), (SIDE, 0.0), (SIDE, SIDE), (0.0, SIDE)];
        add_lines(&path, &whole, zoom, is_flipped);
        add_lines(&path, &grown(&shape, BADGE_GAP), zoom, is_flipped);
        self.cut.setPath(Some(&path));
        // SAFETY: `cut` は、この線にだけ使う。
        unsafe { self.line.setMask(Some(&self.cut)) };
    }

    /// 重ねた層を外し、止まったアイコンを見せる。
    fn remove(&self) {
        self.root.removeFromSuperlayer();
        if let Some(layer) = self.button.layer() {
            // SAFETY: 外すだけなので、ほかの層に影響しない。
            unsafe { layer.setMask(None) };
        }
    }
}

/// 止まったアイコンと同じ色（赤、緑、青）
const WARNING: [f64; 3] = [232.0 / 255.0, 163.0 / 255.0, 61.0 / 255.0];
const CONFLICT: [f64; 3] = [239.0 / 255.0, 95.0 / 255.0, 95.0 / 255.0];

/// 止まったアイコンと同じ所に付ける印。警告は丸、衝突は三角
fn badge_shape(state: TrayState) -> Option<Vec<(f64, f64)>> {
    const SIDES: u32 = 32;
    match state {
        TrayState::Normal | TrayState::Paused => None,
        TrayState::Warning => {
            let angle = |index| f64::from(index) / f64::from(SIDES) * std::f64::consts::TAU;
            let point = |angle: f64| (35.5 + 6.8 * angle.cos(), 7.6 + 6.8 * angle.sin());
            Some((0..SIDES).map(|index| point(angle(index))).collect())
        }
        TrayState::Conflict => Some(vec![(34.6, 0.8), (42.8, 15.4), (26.4, 15.4)]),
    }
}

/// 頂点の平均を中心に、`times` 倍に広げる。
fn grown(shape: &[(f64, f64)], times: f64) -> Vec<(f64, f64)> {
    let count = shape.len() as f64;
    let (x, y) = shape
        .iter()
        .fold((0.0, 0.0), |(x, y), point| (x + point.0, y + point.1));
    let (x, y) = (x / count, y / count);
    let grow = |point: &(f64, f64)| (x + (point.0 - x) * times, y + (point.1 - y) * times);
    shape.iter().map(grow).collect()
}

/// `wave.rs` の座標は上が 0。層の向きに合わせて、上下を直す。
fn add_lines(path: &CGMutablePath, points: &[(f64, f64)], zoom: f64, is_flipped: bool) {
    let place = |&(x, y): &(f64, f64)| {
        let y = if is_flipped { y } else { SIDE - y };
        CGPoint::new(x * zoom, y * zoom)
    };
    let points: Vec<_> = points.iter().map(place).collect();
    // SAFETY: 変換は使わず、点の数は配列の長さと同じ。
    unsafe { CGMutablePath::add_lines(Some(path), null(), points.as_ptr(), points.len()) };
}
