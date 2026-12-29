//! 監視中のセッションが使う、CPU、GPU、メモリの合計と、その最近の動き。

use std::collections::{HashSet, VecDeque};

use serde::Serialize;

use crate::{Millis, ProcessState, Session};

/// 1つにまとめる時間
const STEP: Millis = 20_000;
/// 残す数。合わせて5分になる
const KEPT: usize = 15;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Footprint {
    /// 1コアを100とした使用率
    pub cpu: f32,
    /// GPU 全体を100とした使用率
    pub gpu: f32,
    pub memory: u64,
}

/// 1つの GPU を分け合うので、合わせても 100 は超えない。別々の処理が重なった時間は、二重に数えられている。
pub fn total_gpu(rates: impl IntoIterator<Item = f32>) -> f32 {
    rates.into_iter().sum::<f32>().min(100.0)
}

impl Footprint {
    /// 監視中のセッションの合計。画面の「合計」と同じく、共有するプロセスは1回だけ数える。
    pub fn of(sessions: &[Session]) -> Self {
        let mut shared = HashSet::new();
        let watched = sessions.iter().filter(|session| !session.excluded);
        let processes = watched.map(|session| &session.process).filter(|process| {
            process.state != ProcessState::Shared
                || process.pid.is_none_or(|pid| shared.insert(pid))
        });
        processes.fold(Self::default(), |total, process| Self {
            cpu: total.cpu + process.cpu.unwrap_or_default(),
            gpu: total_gpu([total.gpu, process.gpu]),
            memory: total.memory + process.memory.unwrap_or_default(),
        })
    }
}

/// 最近の合計。20秒ごとの平均で持つ。
#[derive(Default)]
pub struct Recent(VecDeque<Step>);

struct Step {
    /// 時刻を `STEP` で割ったもの
    at: Millis,
    count: u32,
    mean: Footprint,
}

impl Recent {
    pub fn add(&mut self, now: Millis, one: Footprint) {
        let at = now / STEP;
        // 時計を戻したら、前の記録とは並べられない。
        if self.0.back().is_some_and(|last| last.at > at) {
            self.0.clear();
        }
        match self.0.back_mut().filter(|last| last.at == at) {
            Some(last) => last.add(one),
            None => self.0.push_back(Step {
                at,
                count: 1,
                mean: one,
            }),
        }
        let oldest = at - KEPT as Millis;
        while self.0.front().is_some_and(|first| first.at <= oldest) {
            self.0.pop_front();
        }
    }

    /// 古い順の一覧。測っていなかった間は `None` で、最後が今になる。
    pub fn list(&self) -> Vec<Option<Footprint>> {
        let Some(last) = self.0.back() else {
            return Vec::new();
        };
        let mut list = vec![None; KEPT];
        for step in &self.0 {
            list[KEPT - 1 - (last.at - step.at) as usize] = Some(step.mean);
        }
        list
    }
}

impl Step {
    fn add(&mut self, one: Footprint) {
        self.count += 1;
        let Footprint { cpu, gpu, memory } = &mut self.mean;
        *cpu += (one.cpu - *cpu) / self.count as f32;
        *gpu += (one.gpu - *gpu) / self.count as f32;
        *memory = memory
            .saturating_add_signed((one.memory as i64 - *memory as i64) / i64::from(self.count));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(cpu: f32, memory: u64) -> Footprint {
        Footprint {
            cpu,
            gpu: cpu / 2.0,
            memory,
        }
    }

    #[test]
    fn a_step_holds_the_mean() {
        let mut recent = Recent::default();
        assert_eq!(recent.list(), []);
        recent.add(100_000, one(10.0, 100));
        recent.add(102_000, one(20.0, 300));
        recent.add(119_999, one(60.0, 200));
        recent.add(120_000, one(5.0, 50));
        let list = recent.list();
        assert_eq!(list.len(), KEPT);
        assert_eq!(list[KEPT - 2..], [Some(one(30.0, 200)), Some(one(5.0, 50))]);
        assert!(list[..KEPT - 2].iter().all(Option::is_none));
    }

    #[test]
    fn a_pause_stays_empty_and_old_steps_go_away() {
        let mut recent = Recent::default();
        recent.add(0, one(1.0, 1));
        recent.add(STEP, one(2.0, 2));
        recent.add(STEP * 4, one(3.0, 3));
        let list = recent.list();
        let [second, third] = [Some(one(2.0, 2)), Some(one(3.0, 3))];
        assert_eq!(list[KEPT - 4..], [second, None, None, third]);
        // 5分前のものは、もう出さない。
        recent.add(STEP * KEPT as Millis, one(4.0, 4));
        let list = recent.list();
        assert_eq!(list.iter().flatten().count(), 3);
        assert_eq!(list[0], second);
    }

    #[test]
    fn a_clock_set_back_starts_over() {
        let mut recent = Recent::default();
        recent.add(STEP * 9, one(1.0, 1));
        recent.add(STEP * 2, one(2.0, 2));
        assert_eq!(recent.list().into_iter().flatten().count(), 1);
    }
}
