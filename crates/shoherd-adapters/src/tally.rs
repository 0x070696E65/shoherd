//! 容量を調べる仕事の、手分けと進み具合。

use std::sync::{Mutex, PoisonError};
use std::thread::available_parallelism;

use rayon::{ThreadPool, ThreadPoolBuilder};
use shoherd_core::Progress;

/// 同時に動かすスレッドの数。監視とほかのアプリのために、CPU のコアの4分の1を空けておく。
pub(crate) fn workers() -> usize {
    let cores = available_parallelism().map_or(1, usize::from);
    (cores * 3 / 4).max(4)
}

/// フォルダの中を手分けして調べるスレッド。使い終わったら捨てる。
pub(crate) fn crew() -> ThreadPool {
    let crew = ThreadPoolBuilder::new()
        .num_threads(workers())
        // フォルダの深さだけ呼び出しが重なり、待つ間に引き受けた仕事も積み重なる。
        .stack_size(8 * 1024 * 1024);
    crew.build().expect("スレッドを作れる")
}

/// 調べ終えた件数と、今までに分かっている全部の件数。
pub struct Tally<'a> {
    progress: Mutex<Progress>,
    tell: &'a (dyn Fn(Progress) + Sync),
}

impl<'a> Tally<'a> {
    /// `tell` には、件数が変わるたびに伝える。
    pub fn new(tell: &'a (dyn Fn(Progress) + Sync)) -> Self {
        Self {
            progress: Mutex::default(),
            tell,
        }
    }

    /// これから調べるものが `count` 件増えた。
    pub fn expect(&self, count: usize) {
        self.change(|progress| progress.total += count);
    }

    /// 1件を調べ終えた。
    pub fn finish(&self) {
        self.change(|progress| progress.done += 1);
    }

    fn change(&self, change: impl FnOnce(&mut Progress)) {
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut progress);
        // 何本ものスレッドから呼ばれるので、順番が入れ替わらないよう、ロックしたまま伝える。
        (self.tell)(*progress);
    }
}
