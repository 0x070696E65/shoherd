//! メニューバーで動かす絵。標準の波と、AI に作ってもらったアイコン。

use std::ptr::null;

use capataz_core::{Badge, IconArt, IconDesign, MemoryLoad, icon_png};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSImage};
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::CGMutablePath;
use objc2_foundation::NSData;
use objc2_quartz_core::{
    CALayer, CAShapeLayer, kCAFillRuleEvenOdd, kCALineCapRound, kCALineJoinRound,
};

use crate::wave::{SIDE, Wave};

const LINE_WIDTH: f64 = 3.6;
/// 作ったアイコンの、1回りのコマの数
const FRAMES: u16 = 48;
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
    fn advance(&mut self, load: MemoryLoad, seconds: f64);
    fn paint(&mut self, scene: &Scene);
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

    fn advance(&mut self, load: MemoryLoad, seconds: f64) {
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

/// 作ったアイコン。先に描いておいたコマを、色を付けた層の型抜きに使う。
pub struct CustomArt {
    art: IconArt,
    layer: Retained<CALayer>,
    stencil: Retained<CALayer>,
    frames: Vec<Retained<NSImage>>,
    /// 1回りのうち、進んだ割合（0〜1）
    phase: f64,
}

impl CustomArt {
    pub fn new(design: &IconDesign) -> Option<Self> {
        let (layer, stencil) = (CALayer::new(), CALayer::new());
        // SAFETY: `stencil` は、この層にだけ使う。
        unsafe { layer.setMask(Some(&stencil)) };
        Some(Self {
            art: IconArt::new(design)?,
            layer,
            stencil,
            frames: Vec::new(),
            phase: 0.0,
        })
    }
}

impl Art for CustomArt {
    fn layer(&self) -> &CALayer {
        &self.layer
    }

    fn advance(&mut self, load: MemoryLoad, seconds: f64) {
        self.phase = (self.phase + turns(load) * seconds).fract();
    }

    fn paint(&mut self, scene: &Scene) {
        if scene.is_changed {
            let frame = |index| {
                let time = f32::from(index) / f32::from(FRAMES);
                let alpha = self.art.alpha(time, PIXELS, scene.badge);
                let png = icon_png(&[alpha], PIXELS, [0; 3], 0.0)?;
                NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&png))
            };
            self.frames = (0..FRAMES).filter_map(frame).collect();
            self.stencil.setContentsScale(scene.scale);
            self.stencil.setFrame(self.layer.bounds());
        }
        self.layer.setBackgroundColor(Some(&scene.color.CGColor()));
        let index = (self.phase * self.frames.len() as f64) as usize;
        if let Some(frame) = self.frames.get(index) {
            // SAFETY: 層の中身には、NSImage を渡せる。
            unsafe { self.stencil.setContents(Some(frame)) };
        }
    }
}

/// 作ったアイコンが1秒に動く回数。使用量が多いほど速くする。
fn turns(load: MemoryLoad) -> f64 {
    match load {
        MemoryLoad::Calm => 0.0,
        MemoryLoad::Light => 0.5,
        MemoryLoad::Moderate => 0.85,
        MemoryLoad::Heavy => 1.4,
        MemoryLoad::Extreme => 2.4,
    }
}
