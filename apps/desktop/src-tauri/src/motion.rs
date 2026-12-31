//! メニューバーのアイコンの動きの、速さと進み具合。描く仕組みには依存しない。

use std::sync::Arc;
use std::time::Duration;

use shoherd_core::{IconDesign, Load};

/// 動かすもの。
#[derive(Clone, PartialEq)]
pub struct Show {
    pub load: Load,
    /// `None` なら波
    pub icon: Option<Arc<IconDesign>>,
}

/// 動きの進み具合。速さを変えても、続きから進む。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pace {
    /// 速さを変えた時刻（秒）と、そのときの、1回りのうち進んだ割合（0〜1）
    pub since: f64,
    pub phase: f64,
    /// 1秒に回る数
    pub speed: f64,
}

impl Pace {
    pub fn phase_at(self, now: f64) -> f64 {
        (self.phase + (now - self.since) * self.speed).fract()
    }

    pub fn changed(self, now: f64, speed: f64) -> Self {
        Self {
            since: now,
            phase: self.phase_at(now),
            speed,
        }
    }

    /// 止まった絵と同じ姿勢になるまでの時間。動いていなければ `None`
    pub fn until_still(self, now: f64) -> Option<Duration> {
        let left = 1.0 - self.phase_at(now);
        (self.speed > 0.0).then(|| Duration::from_secs_f64(left / self.speed))
    }
}

/// 設計図から描く絵が1秒に動く回数。使用量が多いほど速くする。
pub fn turns(load: Load) -> f64 {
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
