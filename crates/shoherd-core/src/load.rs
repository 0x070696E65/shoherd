/// セッションの動きと、PC にかけている負荷。メニューバーのアイコンの動きの激しさに使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Load {
    /// 動かさない
    #[default]
    Calm,
    /// 進行中のセッションはあるが、負荷は高くない
    Working,
    Light,
    Moderate,
    Heavy,
    Extreme,
}

impl Load {
    /// 1つのセッションの使用量が、警告色にする値の何倍か。行が警告色になると上がり始める。
    pub fn over(used: f64, warning: f64) -> Self {
        match used / warning {
            8.0.. => Self::Extreme,
            4.0.. => Self::Heavy,
            2.0.. => Self::Moderate,
            1.0.. => Self::Light,
            _ => Self::Calm,
        }
    }

    /// 1つのセッションの GPU の使用率。CPU と違って 100 までしかないので、警告色から使い切るまでを4つに分ける。
    pub fn of_gpu(used: f64, warning: f64) -> Self {
        if used < warning {
            return Self::Calm;
        }
        match (used - warning) / (100.0 - warning) {
            0.75.. => Self::Extreme,
            0.5.. => Self::Heavy,
            0.25.. => Self::Moderate,
            _ => Self::Light,
        }
    }

    /// 監視中のセッションのメモリの合計が、PC のメモリのどれくらいか。
    pub fn of_whole(used: u64, total: u64) -> Self {
        if total == 0 {
            return Self::Calm;
        }
        match u128::from(used) * 100 / u128::from(total) {
            90.. => Self::Extreme,
            70.. => Self::Heavy,
            50.. => Self::Moderate,
            30.. => Self::Light,
            _ => Self::Calm,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_starts_with_the_warning_color_and_rises_as_it_doubles() {
        let load = |used| Load::over(used, 80.0);
        for (below, at, load_below, load_at) in [
            (79.9, 80.0, Load::Calm, Load::Light),
            (159.9, 160.0, Load::Light, Load::Moderate),
            (319.9, 320.0, Load::Moderate, Load::Heavy),
            (639.9, 640.0, Load::Heavy, Load::Extreme),
        ] {
            assert_eq!((load(below), load(at)), (load_below, load_at));
        }
        assert_eq!((load(0.0), load(1800.0)), (Load::Calm, Load::Extreme));
        // 値がおかしくても、動かさない。
        assert_eq!(Load::over(0.0, 0.0), Load::Calm);
    }

    #[test]
    fn the_load_rises_until_the_gpu_is_fully_used() {
        let load = |used| Load::of_gpu(used, 60.0);
        for (below, at, load_below, load_at) in [
            (59.9, 60.0, Load::Calm, Load::Light),
            (69.9, 70.0, Load::Light, Load::Moderate),
            (79.9, 80.0, Load::Moderate, Load::Heavy),
            (89.9, 90.0, Load::Heavy, Load::Extreme),
        ] {
            assert_eq!((load(below), load(at)), (load_below, load_at));
        }
        assert_eq!((load(0.0), load(100.0)), (Load::Calm, Load::Extreme));
        // 使い切ったときだけ知らせる設定でも、止まらずに速くなる。
        assert_ne!(Load::of_gpu(100.0, 100.0), Load::Calm);
    }

    #[test]
    fn the_load_rises_at_each_share_of_the_whole_memory() {
        let load = |used| Load::of_whole(used, 1000);
        for (below, load_below, load_at) in [
            (299, Load::Calm, Load::Light),
            (499, Load::Light, Load::Moderate),
            (699, Load::Moderate, Load::Heavy),
            (899, Load::Heavy, Load::Extreme),
        ] {
            assert_eq!((load(below), load(below + 1)), (load_below, load_at));
        }
        assert_eq!((load(0), load(1000)), (Load::Calm, Load::Extreme));
        // 使用量が分からなければ、動かさない。
        assert_eq!(Load::of_whole(5, 0), Load::Calm);
    }
}
