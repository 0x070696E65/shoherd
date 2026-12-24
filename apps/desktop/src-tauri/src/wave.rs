//! メニューバーのアイコンを左から右へ流れる波の形。描く仕組みには依存しない。
//!
//! 座標は `icons/tray/*.png` と同じ 44×44 で、上が 0。

use capataz_core::MemoryLoad;

/// 絵の1辺の長さ
pub const SIDE: f64 = 44.0;
/// 線の左端、右端、基準の高さ。止まっているアイコンと揃える
const LEFT: f64 = 3.9;
const RIGHT: f64 = 40.1;
const BASELINE: f64 = 21.5;
const CENTER: f64 = f64::midpoint(LEFT, RIGHT);
/// 1つの脈の折れ点。中心からの距離と、上向きの高さ
const PULSE: [(f64, f64); 4] = [(-8.4, 0.0), (-3.3, 16.0), (3.6, -16.0), (7.6, 0.0)];
/// 端に近づくと、この長さをかけて脈を平らにする
const TAPER: f64 = 9.5;
/// 激しさが変わるとき、差がおよそ 1/3 になるまでの秒数
const EASE: f64 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Style {
    /// 止まっているアイコンを 1 とした、脈の高さ
    height: f64,
    /// 脈の間隔
    spacing: f64,
    /// 1秒に進む長さ
    speed: f64,
}

/// 使用量が多いほど、高く、密に、速くする。
fn style(load: MemoryLoad) -> Style {
    let (height, spacing, speed) = match load {
        MemoryLoad::Calm => (1.0, 40.0, 0.0),
        MemoryLoad::Light => (0.55, 40.0, 14.0),
        MemoryLoad::Moderate => (0.7, 34.0, 26.0),
        MemoryLoad::Heavy => (0.85, 27.0, 42.0),
        MemoryLoad::Extreme => (1.0, 20.0, 70.0),
    };
    Style {
        height,
        spacing,
        speed,
    }
}

/// 1秒に描く回数。速いほど増やし、1回に動く幅を小さく保つ。
pub fn frame_rate(load: MemoryLoad) -> f64 {
    match load {
        MemoryLoad::Calm | MemoryLoad::Light => 15.0,
        MemoryLoad::Moderate => 24.0,
        MemoryLoad::Heavy => 30.0,
        MemoryLoad::Extreme => 40.0,
    }
}

pub struct Wave {
    style: Style,
    /// 次の脈の位置までの、進んだ割合（0〜1）
    phase: f64,
}

impl Wave {
    /// 止まっているアイコンと同じ形から始める。
    pub fn new() -> Self {
        Self {
            style: style(MemoryLoad::Calm),
            phase: 0.0,
        }
    }

    pub fn advance(&mut self, load: MemoryLoad, seconds: f64) {
        let target = style(load);
        let rate = 1.0 - (-seconds / EASE).exp();
        let toward = |from: f64, to: f64| from + (to - from) * rate;
        self.style = Style {
            height: toward(self.style.height, target.height),
            spacing: toward(self.style.spacing, target.spacing),
            speed: toward(self.style.speed, target.speed),
        };
        self.phase = (self.phase + self.style.speed / self.style.spacing * seconds).fract();
    }

    /// 左から右へ並べた、線の折れ点。
    pub fn points(&self) -> Vec<(f64, f64)> {
        let mut bends = vec![LEFT, LEFT + TAPER, RIGHT - TAPER, RIGHT];
        bends.extend(self.pulses().flat_map(|at| PULSE.map(|(x, _)| at + x)));
        bends.retain(|x| (LEFT..=RIGHT).contains(x));
        bends.sort_by(f64::total_cmp);
        let point = |x| (x, BASELINE - self.height_at(x));
        bends.into_iter().map(point).collect()
    }

    /// 見える範囲にかかる脈の中心。
    fn pulses(&self) -> impl Iterator<Item = f64> {
        let first = CENTER + self.phase * self.style.spacing;
        (-3..=2).map(move |index| first + f64::from(index) * self.style.spacing)
    }

    fn height_at(&self, x: f64) -> f64 {
        let edge = ((x - LEFT).min(RIGHT - x) / TAPER).clamp(0.0, 1.0);
        let pulse: f64 = self.pulses().map(|at| pulse_at(x - at)).sum();
        pulse * edge * self.style.height
    }
}

fn pulse_at(x: f64) -> f64 {
    let sides = PULSE.windows(2).map(|side| (side[0], side[1]));
    sides
        .filter(|((from, _), (to, _))| (*from..*to).contains(&x))
        .map(|((from, low), (to, high))| low + (high - low) * (x - from) / (to - from))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RISING: [MemoryLoad; 4] = [
        MemoryLoad::Light,
        MemoryLoad::Moderate,
        MemoryLoad::Heavy,
        MemoryLoad::Extreme,
    ];

    fn settled(load: MemoryLoad) -> Wave {
        let mut wave = Wave::new();
        for _ in 0..200 {
            wave.advance(load, 0.05);
        }
        wave
    }

    /// いちばん高い所の位置
    fn peak(wave: &Wave) -> f64 {
        let highest = |a: &(f64, f64), b: &(f64, f64)| a.1.total_cmp(&b.1);
        wave.points().into_iter().min_by(highest).unwrap().0
    }

    #[test]
    fn it_starts_from_the_still_icon() {
        let points = Wave::new().points();
        let at = |(x, y): (f64, f64)| (CENTER + x, BASELINE - y);
        for bend in PULSE.map(at) {
            let near = |p: &(f64, f64)| (p.0 - bend.0).abs() < 1e-9 && (p.1 - bend.1).abs() < 1e-9;
            assert!(points.iter().any(near), "{bend:?} {points:?}");
        }
    }

    #[test]
    fn the_wave_moves_from_left_to_right() {
        for load in RISING {
            let mut wave = settled(load);
            wave.phase = 0.0;
            let before = peak(&wave);
            wave.advance(load, 0.05);
            let moved = peak(&wave) - before;
            assert!((moved - style(load).speed * 0.05).abs() < 0.01, "{load:?}");
        }
    }

    #[test]
    fn more_memory_makes_a_higher_denser_and_faster_wave() {
        for pair in RISING.windows(2) {
            let (calmer, rougher) = (style(pair[0]), style(pair[1]));
            assert!(rougher.height > calmer.height);
            assert!(rougher.spacing < calmer.spacing);
            assert!(rougher.speed > calmer.speed);
        }
    }

    #[test]
    fn the_line_stays_inside_the_icon_with_both_ends_flat() {
        for load in RISING {
            let mut wave = settled(load);
            for _ in 0..300 {
                wave.advance(load, 0.013);
                let points = wave.points();
                assert!(points.is_sorted_by(|a, b| a.0 <= b.0));
                assert!(points.iter().all(|(_, y)| (3.0..=SIDE - 3.0).contains(y)));
                assert_eq!(points.first(), Some(&(LEFT, BASELINE)));
                assert_eq!(points.last(), Some(&(RIGHT, BASELINE)));
            }
        }
    }

    #[test]
    fn the_shape_does_not_jump_when_the_load_changes() {
        let mut wave = settled(MemoryLoad::Light);
        for load in [MemoryLoad::Extreme, MemoryLoad::Light] {
            for _ in 0..400 {
                let before: Vec<_> = (4..=40).map(|x| wave.height_at(f64::from(x))).collect();
                wave.advance(load, 0.001);
                for (x, before) in (4..=40).zip(before) {
                    assert!((wave.height_at(f64::from(x)) - before).abs() < 1.0);
                }
            }
        }
    }
}
