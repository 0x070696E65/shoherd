/// メニューバーのアイコンの右上に付ける印。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    /// 丸
    Warning,
    /// 三角
    Conflict,
}

/// 重なる絵と見分けられるよう、印の周りを空ける。印に対する大きさ
const GAP: f64 = 1.35;

impl Badge {
    /// 印の色（赤、緑、青）
    pub fn color(self) -> [u8; 3] {
        match self {
            Self::Warning => [232, 163, 61],
            Self::Conflict => [239, 95, 95],
        }
    }

    /// 輪郭の頂点。絵の1辺を 1 とし、上が 0
    pub fn outline(self) -> Vec<(f64, f64)> {
        const SIDES: u32 = 32;
        match self {
            Self::Warning => {
                let angle = |index| f64::from(index) / f64::from(SIDES) * std::f64::consts::TAU;
                let point =
                    |angle: f64| (0.807 + 0.1545 * angle.cos(), 0.173 + 0.1545 * angle.sin());
                (0..SIDES).map(|index| point(angle(index))).collect()
            }
            Self::Conflict => vec![(0.786, 0.018), (0.973, 0.35), (0.6, 0.35)],
        }
    }

    /// 印の周りで、絵を切り抜く範囲の頂点。
    pub fn gap(self) -> Vec<(f64, f64)> {
        let outline = self.outline();
        let count = outline.len() as f64;
        let sum = |(x, y), point: &(f64, f64)| (x + point.0, y + point.1);
        let (x, y) = outline.iter().fold((0.0, 0.0), sum);
        let (x, y) = (x / count, y / count);
        let grow = |point: &(f64, f64)| (x + (point.0 - x) * GAP, y + (point.1 - y) * GAP);
        outline.iter().map(grow).collect()
    }
}
