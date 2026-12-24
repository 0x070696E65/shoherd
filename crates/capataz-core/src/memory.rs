/// PC のメモリのうち、どれくらいを使っているか。メニューバーのアイコンの動きの激しさに使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum MemoryLoad {
    /// 30% 未満か、分からない
    #[default]
    Calm,
    /// 30% 以上
    Light,
    /// 50% 以上
    Moderate,
    /// 70% 以上
    Heavy,
    /// 90% 以上
    Extreme,
}

impl MemoryLoad {
    pub fn of(used: u64, total: u64) -> Self {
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
    fn the_load_rises_at_each_threshold() {
        let load = |used| MemoryLoad::of(used, 1000);
        for (below, load_below, load_at) in [
            (299, MemoryLoad::Calm, MemoryLoad::Light),
            (499, MemoryLoad::Light, MemoryLoad::Moderate),
            (699, MemoryLoad::Moderate, MemoryLoad::Heavy),
            (899, MemoryLoad::Heavy, MemoryLoad::Extreme),
        ] {
            assert_eq!((load(below), load(below + 1)), (load_below, load_at));
        }
        assert_eq!(
            (load(0), load(1000)),
            (MemoryLoad::Calm, MemoryLoad::Extreme)
        );
        // 使用量が分からなければ、動かさない。
        assert_eq!(MemoryLoad::of(5, 0), MemoryLoad::Calm);
    }
}
