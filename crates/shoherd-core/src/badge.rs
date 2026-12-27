/// メニューバーのアイコンの、絵の右上の隣に付ける印。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    /// 丸
    Warning,
    /// 三角
    Conflict,
}

impl Badge {
    /// 絵と印を合わせた幅。絵の1辺を 1 とする
    pub const WIDTH: f64 = 1.3;

    /// 輪郭の頂点。絵の1辺を 1 とし、上が 0。どんな絵とも重ならないよう、絵の枠の外に置く。
    pub fn outline(self) -> Vec<(f64, f64)> {
        const SIDES: u32 = 32;
        const RADIUS: f64 = 0.125;
        match self {
            Self::Warning => {
                let angle = |index| f64::from(index) / f64::from(SIDES) * std::f64::consts::TAU;
                let point =
                    |angle: f64| (1.145 + RADIUS * angle.cos(), 0.15 + RADIUS * angle.sin());
                (0..SIDES).map(|index| point(angle(index))).collect()
            }
            Self::Conflict => vec![(1.15, 0.02), (1.285, 0.28), (1.015, 0.28)],
        }
    }
}
