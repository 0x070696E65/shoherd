//! メニューバーで動かす絵。波と、設計図から描くもの（羊と、AI に作ってもらったアイコン）。

use std::ptr::null;
use std::time::Duration;

use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSBitmapImageRep, NSColor};
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::{NSArray, NSData, NSString};
use objc2_quartz_core::{
    CACurrentMediaTime, CAKeyframeAnimation, CALayer, CAMediaTiming, CAShapeLayer,
    kCAAnimationDiscrete, kCAFillModeBoth, kCAFillRuleEvenOdd, kCALineCapRound, kCALineJoinRound,
};
use shoherd_core::{Badge, IconArt, IconDesign, Load, icon_png};

use crate::wave::{SIDE, Wave};

const LINE_WIDTH: f64 = 3.6;
/// 設計図から描く絵の、1回りのコマの数。最もゆっくり動かすときに、1秒に30コマになる
const FRAMES: u16 = 60;
/// 1辺の画素数。表示の2倍にして、画素の境目からずれてもぼやけないようにする
const PIXELS: u16 = 72;

/// 描くときの条件。
pub struct Scene {
    pub color: Retained<NSColor>,
    pub badge: Option<Badge>,
    /// 1辺の長さ
    pub size: f64,
    /// 画面の細かさ
    pub scale: f64,
    /// 層の座標で、上が 0 か
    pub is_flipped: bool,
    /// 前に描いたときから、色以外の条件が変わった
    pub is_changed: bool,
}

pub trait Art {
    fn layer(&self) -> &CALayer;
    /// 1秒に `paint` を呼ぶ回数
    fn frame_rate(&self, load: Load) -> f64;
    fn advance(&mut self, load: Load, seconds: f64);
    fn paint(&mut self, scene: &Scene);
    /// 見えない間は、動きを止めておく。
    fn pause(&mut self) {}
    /// 止まった絵と同じ姿勢になるまでの時間。待たずに止めてよければ `None`
    fn until_still(&self) -> Option<Duration> {
        None
    }
}

pub struct WaveArt {
    layer: Retained<CALayer>,
    line: Retained<CAShapeLayer>,
    /// 警告と衝突のときに、右上に付ける印
    badge: Retained<CAShapeLayer>,
    /// 印の周りで、波を切り抜く形
    cut: Retained<CAShapeLayer>,
    wave: Wave,
}

impl WaveArt {
    pub fn new() -> Self {
        let layer = CALayer::new();
        let [line, badge, cut] = [(); 3].map(|()| CAShapeLayer::new());
        line.setFillColor(None);
        // SAFETY: QuartzCore が定義している定数。
        unsafe {
            line.setLineCap(kCALineCapRound);
            line.setLineJoin(kCALineJoinRound);
            cut.setFillRule(kCAFillRuleEvenOdd);
        }
        layer.addSublayer(&line);
        layer.addSublayer(&badge);
        Self {
            layer,
            line,
            badge,
            cut,
            wave: Wave::new(),
        }
    }

    fn paint_badge(&self, scene: &Scene) {
        for layer in [&self.line, &self.badge, &self.cut] {
            layer.setContentsScale(scene.scale);
        }
        self.line.setLineWidth(LINE_WIDTH / SIDE * scene.size);
        let Some(badge) = scene.badge else {
            self.badge.setPath(None);
            // SAFETY: 外すだけなので、ほかの層に影響しない。
            unsafe { self.line.setMask(None) };
            return;
        };
        self.badge.setPath(Some(&scene.path(&[&badge.outline()])));
        let whole = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        self.cut.setPath(Some(&scene.path(&[&whole, &badge.gap()])));
        // SAFETY: `cut` は、この線にだけ使う。
        unsafe { self.line.setMask(Some(&self.cut)) };
    }
}

impl Art for WaveArt {
    fn layer(&self) -> &CALayer {
        &self.layer
    }

    /// 速いほど増やし、1回に動く幅を小さく保つ。
    fn frame_rate(&self, load: Load) -> f64 {
        match load {
            Load::Calm | Load::Working | Load::Light => 30.0,
            Load::Moderate => 40.0,
            Load::Heavy => 50.0,
            Load::Extreme => 60.0,
        }
    }

    fn advance(&mut self, load: Load, seconds: f64) {
        self.wave.advance(load, seconds);
    }

    fn paint(&mut self, scene: &Scene) {
        if scene.is_changed {
            self.paint_badge(scene);
        }
        let color = scene.color.CGColor();
        self.line.setStrokeColor(Some(&color));
        self.badge.setFillColor(Some(&color));
        let points: Vec<_> = self.wave.points();
        let points: Vec<_> = points.iter().map(|(x, y)| (x / SIDE, y / SIDE)).collect();
        self.line.setPath(Some(&scene.path(&[&points])));
    }
}

impl Scene {
    /// 1辺を 1 とし、上が 0 の点を、層の座標の線にする。
    fn path(&self, lines: &[&[(f64, f64)]]) -> CFRetained<CGMutablePath> {
        let path = CGMutablePath::new();
        for points in lines {
            let place = |&(x, y): &(f64, f64)| {
                let y = if self.is_flipped { y } else { 1.0 - y };
                CGPoint::new(x * self.size, y * self.size)
            };
            let points: Vec<_> = points.iter().map(place).collect();
            // SAFETY: 変換は使わず、点の数は配列の長さと同じ。
            unsafe {
                CGMutablePath::add_lines(Some(&path), null(), points.as_ptr(), points.len());
            }
        }
        path
    }
}

/// 設計図から描く絵。先に描いておいたコマを、色を付けた層の型抜きに使う。
///
/// コマの切り替えは macOS に任せる。アプリが1コマずつ替えるより滑らかで、CPU も使わない。
pub struct DesignArt {
    art: IconArt,
    layer: Retained<CALayer>,
    stencil: Retained<CALayer>,
    /// 今のコマに描いてある印。まだコマがなければ `None`
    drawn: Option<Option<Badge>>,
    pace: Pace,
}

impl DesignArt {
    pub fn new(design: &IconDesign) -> Option<Self> {
        let (layer, stencil) = (CALayer::new(), CALayer::new());
        // SAFETY: `stencil` は、この層にだけ使う。
        unsafe { layer.setMask(Some(&stencil)) };
        let mut art = Self {
            art: IconArt::new(design)?,
            layer,
            stencil,
            drawn: None,
            pace: Pace::default(),
        };
        art.change_pace(0.0);
        Some(art)
    }

    fn change_pace(&mut self, speed: f64) {
        self.pace = self.pace.changed(CACurrentMediaTime(), speed);
        self.stencil.setBeginTime(self.pace.since);
        self.stencil.setTimeOffset(self.pace.phase);
        self.stencil.setSpeed(speed as f32);
    }

    /// 1秒で1回りする動きを付ける。実際の速さは、層の速さで変える。
    fn animate(&mut self, badge: Option<Badge>) {
        let frame = |index| {
            let time = f32::from(index) / f32::from(FRAMES);
            let png = icon_png(&[self.art.alpha(time, PIXELS, badge)], PIXELS, [0; 3], 0.0)?;
            let image = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&png))?.CGImage()?;
            let image: &AnyObject = image.as_ref();
            Some(image.retain())
        };
        let frames: Vec<_> = (0..FRAMES).filter_map(frame).collect();
        let key = NSString::from_str("contents");
        let animation = CAKeyframeAnimation::animationWithKeyPath(Some(&key));
        // SAFETY: 層の中身には CGImage を渡せる。ほかは QuartzCore が定義している定数。
        unsafe {
            animation.setValues(Some(&NSArray::from_retained_slice(&frames)));
            animation.setCalculationMode(kCAAnimationDiscrete);
            animation.setFillMode(kCAFillModeBoth);
        }
        // 0 にすると、層の時刻ではなく、付けたときから始まる。
        animation.setBeginTime(f64::EPSILON);
        animation.setDuration(1.0);
        animation.setRepeatCount(f32::INFINITY);
        animation.setRemovedOnCompletion(false);
        self.stencil.addAnimation_forKey(&animation, Some(&key));
        self.drawn = Some(badge);
    }
}

impl Art for DesignArt {
    fn layer(&self) -> &CALayer {
        &self.layer
    }

    /// 動きは macOS に任せるので、場所と明暗を合わせ直すだけでよい。
    fn frame_rate(&self, _load: Load) -> f64 {
        4.0
    }

    fn advance(&mut self, load: Load, _seconds: f64) {
        let speed = turns(load);
        if self.pace.speed != speed {
            self.change_pace(speed);
        }
    }

    fn paint(&mut self, scene: &Scene) {
        self.layer.setBackgroundColor(Some(&scene.color.CGColor()));
        if scene.is_changed {
            self.stencil.setContentsScale(scene.scale);
            self.stencil.setFrame(self.layer.bounds());
        }
        if self.drawn != Some(scene.badge) {
            self.animate(scene.badge);
        }
    }

    fn pause(&mut self) {
        if self.pace.speed != 0.0 {
            self.change_pace(0.0);
        }
    }

    fn until_still(&self) -> Option<Duration> {
        self.pace.until_still(CACurrentMediaTime())
    }
}

/// 動きの進み具合。速さを変えても、続きから進む。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Pace {
    /// 速さを変えた時刻（秒）と、そのときの、1回りのうち進んだ割合（0〜1）
    since: f64,
    phase: f64,
    /// 1秒に回る数
    speed: f64,
}

impl Pace {
    fn phase_at(self, now: f64) -> f64 {
        (self.phase + (now - self.since) * self.speed).fract()
    }

    fn changed(self, now: f64, speed: f64) -> Self {
        Self {
            since: now,
            phase: self.phase_at(now),
            speed,
        }
    }

    fn until_still(self, now: f64) -> Option<Duration> {
        let left = 1.0 - self.phase_at(now);
        (self.speed > 0.0).then(|| Duration::from_secs_f64(left / self.speed))
    }
}

/// 設計図から描く絵が1秒に動く回数。使用量が多いほど速くする。
fn turns(load: Load) -> f64 {
    match load {
        Load::Calm => 0.0,
        Load::Working => 0.5,
        Load::Light => 0.75,
        Load::Moderate => 1.1,
        Load::Heavy => 1.6,
        Load::Extreme => 2.4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pace_goes_on_from_where_it_was() {
        let slow = Pace::default().changed(100.0, 0.5);
        assert_eq!(slow.phase_at(100.0), 0.0);
        assert_eq!(slow.phase_at(101.0), 0.5);
        let fast = slow.changed(101.5, 2.0);
        assert_eq!(fast.phase_at(101.5), 0.75);
        assert_eq!(fast.phase_at(101.75), 0.25);
        let paused = fast.changed(101.75, 0.0);
        assert_eq!(paused.phase_at(500.0), 0.25);
    }

    #[test]
    fn it_waits_only_until_the_still_pose() {
        let pace = Pace::default().changed(10.0, 0.5);
        assert_eq!(pace.until_still(10.5), Some(Duration::from_millis(1500)));
        assert_eq!(pace.changed(10.5, 0.0).until_still(11.0), None);
    }
}
