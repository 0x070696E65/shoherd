//! 標準のアイコンにする、右へ歩く羊。
//!
//! 足を交互に出しながら、少しだけ跳ねる。大きく跳ねると見ていて酔う。小さくしてもつぶれないよう、
//! 足は前と後ろに1本ずつにする。
//! 止まった絵を写した `app-icon.svg` と `Sheep.tsx` があるので、形を変えたら両方も直す。

use std::f32::consts::FRAC_PI_2;

use crate::icon::{IconDesign, Ink, Motion, MotionKind, Part, Point, Shape};

/// 毛のふくらみの、中心と半径。最初の1つはしっぽ
const WOOL: [(f32, f32, f32); 9] = [
    (2.7, 9.0, 1.6),
    (4.7, 9.2, 2.6),
    (7.2, 6.5, 2.8),
    (11.5, 6.1, 2.9),
    (15.0, 7.6, 2.6),
    (14.7, 11.6, 2.7),
    (12.4, 14.2, 2.5),
    (8.9, 14.6, 2.7),
    (5.6, 12.6, 2.8),
];
const BODY: [(f32, f32); 2] = [(4.4, 6.0), (15.6, 14.8)];
const HEAD: [(f32, f32); 8] = [
    (15.66, 7.55),
    (17.7, 5.93),
    (20.43, 6.93),
    (22.23, 9.27),
    (22.75, 11.8),
    (21.68, 12.96),
    (18.88, 12.37),
    (15.59, 10.91),
];
/// 同じ点を重ねた所は、丸まらずにとがる。
const EAR: [(f32, f32); 14] = [
    (16.1, 6.8),
    (16.67, 7.86),
    (16.68, 8.7),
    (16.37, 9.42),
    (15.83, 10.05),
    (15.15, 10.63),
    (14.42, 11.19),
    (14.42, 11.19),
    (14.42, 11.19),
    (14.33, 10.32),
    (14.29, 9.46),
    (14.37, 8.65),
    (14.62, 7.91),
    (15.14, 7.27),
];
const EYE: (f32, f32, f32) = (20.1, 9.25, 0.85);
/// 後ろ足と前足の、付け根の横の位置、外への傾き（度）、踏み出す順（1回りのうちの割合）。
/// 傾けておかないと、内側へ振ったときに足先がくっつく。
const LEGS: [(f32, f32, f32); 2] = [(6.2, 4.0, 0.25), (13.8, -4.0, 0.75)];

/// 跳ねる高さ。止まった絵がずれないよう、真ん中の高さから始めて先に上がる
const HOP: f32 = 0.75;

pub fn sheep() -> IconDesign {
    let nod = || vec![motion(MotionKind::Swing, 15.5, 9.0, 2.0, 0.1), hop()];
    let shape = |ink, points: &[(f32, f32)]| part(Shape::Blob, ink, points, nod());
    let mut parts: Vec<_> = LEGS.map(leg).into();
    parts.push(part(Shape::Ellipse, Ink::Fill, &BODY, vec![hop()]));
    parts.extend(WOOL.map(|circle| round(Ink::Fill, circle, vec![hop()])));
    // 1色で描くので、頭と耳の周りを空けて体と見分けられるようにする。
    parts.push(shape(Ink::Erase, &grown(&HEAD, 1.3)));
    parts.push(shape(Ink::Fill, &HEAD));
    parts.push(shape(Ink::Erase, &grown(&EAR, 1.05)));
    parts.push(shape(Ink::Fill, &EAR));
    parts.push(round(Ink::Erase, EYE, nod()));
    IconDesign {
        name: "羊".into(),
        parts,
    }
}

/// 下へ細くなり、先が丸い足。後ろへ振る間は地面に着き、前へ振る間は少し上がる。
fn leg((x, lean, phase): (f32, f32, f32)) -> Part {
    const HIP: f32 = 12.6;
    const LENGTH: f32 = 8.1;
    const TOP: f32 = 1.3;
    const FOOT: f32 = 1.0;
    const ROUND: f32 = 0.92;
    const LIFT: f32 = 0.45;
    let ankle = LENGTH - ROUND;
    let side = |down: f32| (TOP + (FOOT - TOP) * down, ankle * down);
    let toe = |step: u8| {
        let (sin, cos) = (FRAC_PI_2 * f32::from(step) / 4.0).sin_cos();
        (FOOT - ROUND + ROUND * cos, ankle + ROUND * sin)
    };
    let mut right = vec![side(0.0), side(0.0), side(0.5), side(0.92)];
    right.extend((0..=4).map(toe));
    let left = right.iter().rev().map(|&(across, down)| (-across, down));
    let outline: Vec<_> = right.iter().copied().chain(left).collect();
    let (sin, cos) = lean.to_radians().sin_cos();
    let placed = |(across, down)| {
        let (leaned, height) = (across * cos - down * sin, across * sin + down * cos);
        (x + leaned, HIP + height)
    };
    let points: Vec<_> = outline.into_iter().map(placed).collect();
    let motions = vec![
        motion(MotionKind::Swing, x, HIP, 16.0, phase),
        motion(MotionKind::Move, 0.0, LIFT, 0.0, phase + 0.25),
        hop(),
    ];
    part(Shape::Blob, Ink::Fill, &points, motions)
}

fn hop() -> Motion {
    motion(MotionKind::Move, 0.0, -HOP, 0.0, 0.0)
}

fn part(shape: Shape, ink: Ink, points: &[(f32, f32)], motions: Vec<Motion>) -> Part {
    let points = points.iter().map(|&(x, y)| Point { x, y }).collect();
    Part {
        shape,
        ink,
        width: 1.0,
        points,
        motions,
    }
}

fn round(ink: Ink, (x, y, radius): (f32, f32, f32), motions: Vec<Motion>) -> Part {
    let corners = [(x - radius, y - radius), (x + radius, y + radius)];
    part(Shape::Ellipse, ink, &corners, motions)
}

fn motion(kind: MotionKind, x: f32, y: f32, amount: f32, phase: f32) -> Motion {
    Motion {
        kind,
        x,
        y,
        amount,
        cycles: 1.0,
        phase,
    }
}

/// 形の真ん中から、外へ `by` だけ広げる。
fn grown(points: &[(f32, f32)], by: f32) -> Vec<(f32, f32)> {
    let count = points.len() as f32;
    let (x, y) = points
        .iter()
        .fold((0.0, 0.0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
    let (x, y) = (x / count, y / count);
    let outward = |&(from_x, from_y): &(f32, f32)| {
        let (across, down) = (from_x - x, from_y - y);
        let zoom = 1.0 + by / across.hypot(down);
        (x + across * zoom, y + down * zoom)
    };
    points.iter().map(outward).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IconArt;

    #[test]
    fn it_hops_only_a_little_around_the_still_picture() {
        const SIDE: u16 = 240;
        let art = IconArt::new(&sheep()).unwrap();
        let top = |index: u8| {
            let alpha = art.alpha(f32::from(index) / 24.0, SIDE, None);
            let first = alpha.iter().position(|one| *one > 100).unwrap();
            first / usize::from(SIDE)
        };
        let still = top(0);
        let tops: Vec<_> = (0..24).map(top).collect();
        // 上下とも、1辺の 2% から 5% まで。
        assert!((5..=12).contains(&(still - tops.iter().min().unwrap())));
        assert!((5..=12).contains(&(tops.iter().max().unwrap() - still)));
    }
}
