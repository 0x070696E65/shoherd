//! メニューバーのアイコンの設計図と、そこから絵を作る処理。
//!
//! 設計図は AI が書く。値はすべて範囲に収め、コードや画像は受け取らない。

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke,
    Transform,
};

use crate::Badge;
use crate::text::short_name;

/// 設計図の1辺の長さ
const SIDE: f32 = 24.0;
/// 絵の周りに残す余白
const MARGIN: f32 = 0.8;
const MAX_PARTS: usize = 24;
const MAX_POINTS: usize = 64;
const MAX_MOTIONS: usize = 4;
/// 大きさを合わせるときに、動きの中で調べるコマの数
const SAMPLES: u16 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    /// 折れ線
    Line,
    /// 点を滑らかに通る線
    Curve,
    /// 直線で閉じた形
    Polygon,
    /// 点を滑らかに通って閉じた形
    Blob,
    /// 向かい合う2つの角で決まる楕円
    Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ink {
    Stroke,
    Fill,
    /// 先に描いたものを消す
    Erase,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MotionKind {
    /// (`x`, `y`) の幅で行き来する
    Move,
    /// (`x`, `y`) を中心に、`amount` 度まで揺れる
    Swing,
    /// (`x`, `y`) を中心に回り続ける。`amount` が負なら逆に回る
    Spin,
    /// (`x`, `y`) を中心に、`amount` の割合で伸び縮みする
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub kind: MotionKind,
    pub x: f32,
    pub y: f32,
    pub amount: f32,
    /// 1回りの間に繰り返す数
    pub cycles: f32,
    /// ずらす割合（0〜1）
    pub phase: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub shape: Shape,
    pub ink: Ink,
    /// 線の太さ
    pub width: f32,
    pub points: Vec<Point>,
    pub motions: Vec<Motion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconDesign {
    pub name: String,
    pub parts: Vec<Part>,
}

/// AI に渡す、設計図の形。
pub fn icon_schema() -> serde_json::Value {
    let number = || serde_json::json!({"type": "number"});
    let choice = |names: &[&str]| serde_json::json!({"type": "string", "enum": names});
    let object = |properties: serde_json::Value| {
        let names: Vec<_> = properties
            .as_object()
            .into_iter()
            .flat_map(|all| all.keys().cloned())
            .collect();
        serde_json::json!({
            "type": "object",
            "additionalProperties": false,
            "required": names,
            "properties": properties,
        })
    };
    let list = |item: serde_json::Value| serde_json::json!({"type": "array", "items": item});
    let motion = object(serde_json::json!({
        "kind": choice(&["move", "swing", "spin", "scale"]),
        "x": number(), "y": number(), "amount": number(), "cycles": number(), "phase": number(),
    }));
    let part = object(serde_json::json!({
        "shape": choice(&["line", "curve", "polygon", "blob", "ellipse"]),
        "ink": choice(&["stroke", "fill", "erase"]),
        "width": number(),
        "points": list(object(serde_json::json!({"x": number(), "y": number()}))),
        "motions": list(motion),
    }));
    object(serde_json::json!({"name": {"type": "string"}, "parts": list(part)}))
}

impl IconDesign {
    /// 画面に出す、短い名前。
    pub fn title(&self) -> String {
        short_name(&self.name)
    }
}

struct Piece {
    path: Path,
    /// `None` なら塗りつぶす
    stroke: Option<Stroke>,
    erases: bool,
    motions: Vec<Motion>,
}

/// 設計図から用意した、いつでも描ける絵。
pub struct IconArt {
    pieces: Vec<Piece>,
    /// 絵が枠にちょうど収まるようにする
    fit: Transform,
}

impl IconArt {
    /// 何も見えないか、ほぼ塗りつぶしになる設計図なら `None`
    pub fn new(design: &IconDesign) -> Option<Self> {
        let pieces: Vec<_> = design
            .parts
            .iter()
            .take(MAX_PARTS)
            .filter_map(Piece::new)
            .collect();
        let fit = fit(&pieces)?;
        let art = Self { pieces, fit };
        let alpha = art.alpha(0.0, 36);
        let inked = alpha.iter().filter(|one| **one > 100).count() as f64 / alpha.len() as f64;
        (0.03..0.9).contains(&inked).then_some(art)
    }

    /// 1回りのうち `time`（0〜1）の時点の絵。1辺が `side` の、左上から並べた濃さを返す。
    pub fn alpha(&self, time: f32, side: u16) -> Vec<u8> {
        let Some(mut canvas) = Pixmap::new(side.into(), side.into()) else {
            return Vec::new();
        };
        let zoom = f32::from(side) / SIDE;
        let whole = self.fit.post_scale(zoom, zoom);
        for piece in &self.pieces {
            let place = piece.placed(time).post_concat(whole);
            let paint = ink(piece.erases);
            match &piece.stroke {
                Some(stroke) => canvas.stroke_path(&piece.path, &paint, stroke, place, None),
                None => canvas.fill_path(&piece.path, &paint, FillRule::Winding, place, None),
            }
        }
        opacity(&canvas)
    }
}

/// 1辺が `side` の絵の隣に印を並べる。広がった絵と、その幅を返す。
pub fn with_badge(alpha: &[u8], side: u16, badge: Badge) -> Option<(Vec<u8>, u16)> {
    let width = (f64::from(side) * Badge::WIDTH).ceil() as u16;
    let mut canvas = Pixmap::new(width.into(), side.into())?;
    let points = badge.outline().into_iter();
    let path = straight(points.map(|(x, y)| (x as f32, y as f32)).collect(), true)?;
    let zoom = Transform::from_scale(side.into(), side.into());
    canvas.fill_path(&path, &ink(false), FillRule::Winding, zoom, None);
    let mut wide = opacity(&canvas);
    let rows = wide.chunks_mut(width.into());
    for (row, art) in rows.zip(alpha.chunks(side.into())) {
        row[..art.len()].copy_from_slice(art);
    }
    Some((wide, width))
}

fn opacity(canvas: &Pixmap) -> Vec<u8> {
    canvas.pixels().iter().map(|pixel| pixel.alpha()).collect()
}

fn ink(erases: bool) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(Color::BLACK);
    if erases {
        paint.blend_mode = BlendMode::DestinationOut;
    }
    paint
}

/// 動いている間もはみ出さず、小さすぎもしない大きさと位置。
fn fit(pieces: &[Piece]) -> Option<Transform> {
    let mut bounds: Option<Rect> = None;
    for index in 0..SAMPLES {
        let time = f32::from(index) / f32::from(SAMPLES);
        for piece in pieces.iter().filter(|piece| !piece.erases) {
            let path = piece.path.clone().transform(piece.placed(time))?;
            let edge = piece.stroke.as_ref().map_or(0.0, |line| line.width / 2.0);
            let own = path.bounds().outset(edge, edge)?;
            bounds = Some(match bounds {
                Some(all) => all.join(&own)?,
                None => own,
            });
        }
    }
    let bounds = bounds?;
    let longest = bounds.width().max(bounds.height());
    let zoom = (SIDE - MARGIN * 2.0) / longest.max(1.0);
    let (x, y) = (
        bounds.left() + bounds.width() / 2.0,
        bounds.top() + bounds.height() / 2.0,
    );
    let centered = Transform::from_translate(-x, -y).post_scale(zoom, zoom);
    Some(centered.post_translate(SIDE / 2.0, SIDE / 2.0))
}

impl Piece {
    /// 点が足りない部品は使わない。
    fn new(part: &Part) -> Option<Self> {
        let keep = |value: f32| value.clamp(-SIDE, SIDE * 2.0);
        let points = part.points.iter().take(MAX_POINTS);
        let points: Vec<_> = points.map(|one| (keep(one.x), keep(one.y))).collect();
        let (path, is_closed) = match part.shape {
            Shape::Line => (straight(points, false)?, false),
            Shape::Curve => (smooth(&points, false)?, false),
            Shape::Polygon => (straight(points, true)?, true),
            Shape::Blob => (smooth(&points, true)?, true),
            Shape::Ellipse => {
                let [(left, top), (right, bottom), ..] = points[..] else {
                    return None;
                };
                let (left, right) = (left.min(right), left.max(right));
                let (top, bottom) = (top.min(bottom), top.max(bottom));
                let frame = Rect::from_ltrb(left, top, right, bottom)?;
                (PathBuilder::from_oval(frame)?, true)
            }
        };
        // 閉じていない線は塗れないので、線として扱う。
        let is_line = part.ink == Ink::Stroke || !is_closed;
        Some(Self {
            path,
            stroke: is_line.then(|| Stroke {
                width: part.width.clamp(0.6, 8.0),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            }),
            erases: part.ink == Ink::Erase,
            motions: part.motions.iter().take(MAX_MOTIONS).copied().collect(),
        })
    }

    fn placed(&self, time: f32) -> Transform {
        let start = Transform::identity();
        self.motions.iter().fold(start, |place, motion| {
            place.post_concat(motion.at(time.clamp(0.0, 1.0)))
        })
    }
}

impl Motion {
    fn at(&self, time: f32) -> Transform {
        // 整数にしないと、1回りしたときに絵が跳ぶ。
        let cycles = self.cycles.round().clamp(1.0, 3.0);
        let turned = cycles * time + self.phase.clamp(-1.0, 1.0);
        let swing = (turned * TAU).sin();
        let (x, y) = (
            self.x.clamp(-SIDE, SIDE * 2.0),
            self.y.clamp(-SIDE, SIDE * 2.0),
        );
        match self.kind {
            MotionKind::Move => {
                let reach = SIDE / 2.0;
                let (x, y) = (x.clamp(-reach, reach), y.clamp(-reach, reach));
                Transform::from_translate(x * swing, y * swing)
            }
            MotionKind::Swing => {
                Transform::from_rotate_at(self.amount.clamp(-180.0, 180.0) * swing, x, y)
            }
            MotionKind::Spin => {
                Transform::from_rotate_at(360.0 * turned * self.amount.signum(), x, y)
            }
            MotionKind::Scale => {
                let size = 1.0 + self.amount.clamp(-0.9, 0.9) * swing;
                let scaled = Transform::from_translate(-x, -y).post_scale(size, size);
                scaled.post_translate(x, y)
            }
        }
    }
}

fn straight(points: Vec<(f32, f32)>, is_closed: bool) -> Option<Path> {
    let mut path = PathBuilder::new();
    for (index, (x, y)) in points.into_iter().enumerate() {
        if index == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    if is_closed {
        path.close();
    }
    path.finish()
}

/// すべての点を通る、滑らかな線（Catmull-Rom）。
fn smooth(points: &[(f32, f32)], is_closed: bool) -> Option<Path> {
    let count = points.len();
    if count < 2 {
        return None;
    }
    // 開いた線の端では、端の点を繰り返す。
    let at = |index: isize| {
        let count = count as isize;
        let index = if is_closed {
            index.rem_euclid(count)
        } else {
            index.clamp(0, count - 1)
        };
        points[index as usize]
    };
    let mut path = PathBuilder::new();
    path.move_to(points[0].0, points[0].1);
    let sections = if is_closed { count } else { count - 1 };
    for index in 0..sections as isize {
        let (before, from, to, after) = (at(index - 1), at(index), at(index + 1), at(index + 2));
        path.cubic_to(
            from.0 + (to.0 - before.0) / 6.0,
            from.1 + (to.1 - before.1) / 6.0,
            to.0 - (after.0 - from.0) / 6.0,
            to.1 - (after.1 - from.1) / 6.0,
            to.0,
            to.1,
        );
    }
    if is_closed {
        path.close();
    }
    path.finish()
}

/// 1色の絵を PNG にする。コマが2つ以上なら、`seconds` で1回りして繰り返す。
pub fn icon_png(frames: &[Vec<u8>], side: u16, color: [u8; 3], seconds: f32) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, side.into(), side.into());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if frames.len() > 1 {
        let count = u32::try_from(frames.len()).ok()?;
        encoder.set_animated(count, 0).ok()?;
        let delay = seconds * 1000.0 / count as f32;
        encoder.set_frame_delay(delay.round() as u16, 1000).ok()?;
        encoder.set_blend_op(png::BlendOp::Source).ok()?;
    }
    let mut writer = encoder.write_header().ok()?;
    for frame in frames {
        writer.write_image_data(&painted(frame, color)).ok()?;
    }
    writer.finish().ok()?;
    Some(png)
}

/// 濃さだけの絵に色を付けた、赤、緑、青、濃さの並び。
pub fn painted(alpha: &[u8], [red, green, blue]: [u8; 3]) -> Vec<u8> {
    let pixel = |alpha: &u8| [red, green, blue, *alpha];
    alpha.iter().flat_map(pixel).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(shape: Shape, ink: Ink, points: &[(f32, f32)], motions: Vec<Motion>) -> Part {
        let points = points.iter().map(|&(x, y)| Point { x, y }).collect();
        Part {
            shape,
            ink,
            width: 2.0,
            points,
            motions,
        }
    }

    fn motion(kind: MotionKind, x: f32, y: f32, amount: f32) -> Motion {
        Motion {
            kind,
            x,
            y,
            amount,
            cycles: 1.0,
            phase: 0.0,
        }
    }

    fn art(parts: Vec<Part>) -> Option<IconArt> {
        let name = "見本".into();
        IconArt::new(&IconDesign { name, parts })
    }

    const BOX: [(f32, f32); 4] = [(4.0, 4.0), (20.0, 4.0), (20.0, 20.0), (4.0, 20.0)];

    fn share(alpha: &[u8]) -> f64 {
        alpha.iter().map(|one| f64::from(*one) / 255.0).sum::<f64>() / alpha.len() as f64
    }

    #[test]
    fn every_shape_can_be_drawn() {
        for shape in [Shape::Line, Shape::Curve, Shape::Polygon, Shape::Blob] {
            assert!(
                art(vec![part(shape, Ink::Stroke, &BOX, vec![])]).is_some(),
                "{shape:?}"
            );
        }
        let ball = art(vec![part(
            Shape::Ellipse,
            Ink::Fill,
            &[BOX[0], BOX[2]],
            vec![],
        )]);
        // 枠いっぱいの丸は、およそ π/4。
        assert!((share(&ball.unwrap().alpha(0.0, 72)) - 0.68).abs() < 0.03);
    }

    #[test]
    fn small_and_misplaced_drawings_fill_the_frame() {
        let tiny = [(30.0, 40.0), (32.0, 40.0), (32.0, 42.0), (30.0, 42.0)];
        let art = art(vec![part(Shape::Polygon, Ink::Fill, &tiny, vec![])]).unwrap();
        assert!(share(&art.alpha(0.0, 72)) > 0.8);
    }

    #[test]
    fn moving_parts_stay_inside_the_frame_and_the_loop_is_seamless() {
        for kind in [
            motion(MotionKind::Move, 9.0, 3.0, 0.0),
            motion(MotionKind::Swing, 12.0, 20.0, 70.0),
            motion(MotionKind::Spin, 6.0, 6.0, -1.0),
            motion(MotionKind::Scale, 12.0, 12.0, 0.5),
        ] {
            let bar = [(8.0, 11.0), (16.0, 11.0), (16.0, 14.0), (8.0, 14.0)];
            let art = art(vec![part(Shape::Polygon, Ink::Fill, &bar, vec![kind])]).unwrap();
            for index in 0..24_u16 {
                let alpha = art.alpha(f32::from(index) / 24.0, 48);
                let edge = |at: usize| {
                    at.is_multiple_of(48) || at % 48 == 47 || at / 48 == 0 || at / 48 == 47
                };
                let touched = alpha
                    .iter()
                    .enumerate()
                    .any(|(at, one)| edge(at) && *one > 40);
                assert!(!touched, "{kind:?} {index}");
            }
            let (first, quarter, last) =
                (art.alpha(0.0, 48), art.alpha(0.25, 48), art.alpha(1.0, 48));
            assert_ne!(first, quarter, "{kind:?}");
            let gap = first.iter().zip(&last).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(gap.unwrap() < 8, "{kind:?}");
        }
    }

    #[test]
    fn erasing_cuts_a_hole() {
        let eye = [(8.0, 8.0), (16.0, 16.0)];
        let solid = part(Shape::Polygon, Ink::Fill, &BOX, vec![]);
        let hole = part(Shape::Ellipse, Ink::Erase, &eye, vec![]);
        // 隙間のない四角は、ほぼ塗りつぶしなので少し細くする。
        let art = art(vec![solid, hole]).unwrap();
        let alpha = art.alpha(0.0, 48);
        assert_eq!((alpha[24 * 48 + 24], alpha[5 * 48 + 5]), (0, 255));
    }

    #[test]
    fn unusable_designs_are_refused() {
        assert!(art(vec![]).is_none());
        let dot = part(Shape::Line, Ink::Stroke, &[(3.0, 3.0)], vec![]);
        assert!(art(vec![dot]).is_none());
        let hole = part(Shape::Polygon, Ink::Erase, &BOX, vec![]);
        assert!(art(vec![hole]).is_none());
    }

    #[test]
    fn extreme_values_are_kept_within_limits() {
        let wild = Motion {
            cycles: 1e30,
            phase: -1e30,
            ..motion(MotionKind::Swing, 1e30, -1e30, 1e30)
        };
        let mut wide = part(Shape::Curve, Ink::Stroke, &[(-1e30, 1e30); 999], vec![]);
        wide.points[1] = Point { x: 1e30, y: -1e30 };
        wide.width = 1e30;
        let square = part(Shape::Polygon, Ink::Stroke, &BOX, vec![wild; 99]);
        if let Some(art) = art([vec![square; 500], vec![wide]].concat()) {
            assert!(art.pieces.len() <= MAX_PARTS);
            assert_eq!(art.alpha(0.3, 36).len(), 36 * 36);
        }
    }

    #[test]
    fn a_badge_is_added_beside_the_picture() {
        const SIDE: u16 = 96;
        let full = vec![255; usize::from(SIDE) * usize::from(SIDE)];
        for badge in [Badge::Warning, Badge::Conflict] {
            let (alpha, width) = with_badge(&full, SIDE, badge).unwrap();
            let edge = usize::from(SIDE);
            let rows: Vec<_> = alpha.chunks(width.into()).collect();
            assert_eq!(rows.len(), edge);
            // 枠いっぱいの絵も欠けず、印との間が空く。
            assert!(
                rows.iter()
                    .all(|row| row[..edge].iter().all(|one| *one == 255))
            );
            assert!(rows.iter().all(|row| row[edge] == 0), "{badge:?}");
            let inked = rows.iter().filter(|row| row[edge..].contains(&255)).count();
            assert!((20..=30).contains(&inked), "{badge:?} {inked}");
            // 右端と上端で切れない。
            assert!(
                rows.iter().all(|row| *row.last().unwrap() < 100),
                "{badge:?}"
            );
            assert!(rows[0][edge..].iter().all(|one| *one == 0), "{badge:?}");
        }
    }

    #[test]
    fn frames_become_an_animated_png() {
        let frames = vec![vec![0; 16], vec![255; 16]];
        let png = icon_png(&frames, 4, [1, 2, 3], 1.0).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(&png))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().animation_control().unwrap().num_frames, 2);
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut data).unwrap();
        reader.next_frame(&mut data).unwrap();
        assert_eq!(data[..4], [1, 2, 3, 255]);
        let still = icon_png(&frames[..1], 4, [0; 3], 1.0).unwrap();
        let still = png::Decoder::new(std::io::Cursor::new(&still)).read_info();
        assert!(still.unwrap().info().animation_control().is_none());
    }

    /// 構造体と、AI に渡す形が食い違っていないか。
    #[test]
    fn the_schema_names_the_fields_of_the_design() {
        let spin = motion(MotionKind::Spin, 1.0, 1.0, 1.0);
        let design = IconDesign {
            name: "x".into(),
            parts: vec![part(Shape::Line, Ink::Stroke, &BOX, vec![spin])],
        };
        fn check(schema: &serde_json::Value, value: &serde_json::Value) {
            if let Some(value) = value.as_object() {
                let properties = schema["properties"].as_object().unwrap();
                assert!(value.keys().eq(properties.keys()), "{schema}");
                for (name, value) in value {
                    check(&properties[name], value);
                }
            } else if let Some(items) = value.as_array() {
                check(&schema["items"], &items[0]);
            } else if let Some(names) = schema["enum"].as_array() {
                assert!(names.contains(value));
            }
        }
        check(&icon_schema(), &serde_json::to_value(&design).unwrap());
    }
}
