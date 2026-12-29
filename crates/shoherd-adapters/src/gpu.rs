//! プロセスごとの GPU 使用率。
//!
//! macOS は、GPU を使うアプリの接続ごとに、使った時間の合計を持っている。管理者の権限がなくても
//! 読めるので、前に読んだときからの増え方を使用率にする。

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// プロセスごとの値を読める OS か。
pub const IS_READABLE: bool = cfg!(target_os = "macos");

/// これより短い間隔では、増え方が粗くて使用率にならない。
const SHORTEST: Duration = Duration::from_millis(900);

/// GPU への接続。1つのプロセスがいくつも持つことがある。
struct Client {
    id: u64,
    pid: u32,
    /// 使った時間の合計（ナノ秒）
    used: u64,
}

#[derive(Default)]
pub struct GpuMeter {
    /// 前に読んだときの、接続ごとの合計
    before: HashMap<u64, u64>,
    read_at: Option<Instant>,
    rates: HashMap<u32, f32>,
}

impl GpuMeter {
    /// 今の使用率を測り直す。
    pub fn read(&mut self) {
        let now = Instant::now();
        if self.read_at.is_none_or(|before| now - before >= SHORTEST) {
            self.update(&clients(), now);
        }
    }

    /// GPU 全体を100とした使用率。使っていなければ 0
    pub fn rate_of(&self, pid: u32) -> f32 {
        self.rates.get(&pid).copied().unwrap_or_default()
    }

    fn update(&mut self, clients: &[Client], now: Instant) {
        self.rates.clear();
        // 初めて読むときは、それまでの合計しか分からない。
        if let Some(before) = self.read_at {
            let passed = (now - before).as_nanos() as f64;
            for client in clients {
                // 前になかった接続は、その後に始まったので、すべてこの間に使っている。
                let before = self.before.get(&client.id).copied().unwrap_or_default();
                let used = client.used.saturating_sub(before);
                if used > 0 {
                    *self.rates.entry(client.pid).or_default() +=
                        (used as f64 / passed * 100.0) as f32;
                }
            }
        }
        self.before.clear();
        let totals = clients.iter().map(|client| (client.id, client.used));
        self.before.extend(totals);
        self.read_at = Some(now);
    }
}

#[cfg(target_os = "macos")]
use macos::clients;

#[cfg(not(target_os = "macos"))]
fn clients() -> Vec<Client> {
    Vec::new()
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2_core_foundation::{
        CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, ConcreteType,
    };
    use objc2_io_kit::{
        IOIteratorNext, IOObjectRelease, IORegistryEntryCreateCFProperty,
        IORegistryEntryGetChildIterator, IORegistryEntryGetRegistryEntryID,
        IOServiceGetMatchingServices, IOServiceMatching, io_object_t, kIOServicePlane,
    };

    use super::Client;

    /// 使い終わると返す、カーネルの物への参照。
    struct Object(io_object_t);

    impl Drop for Object {
        fn drop(&mut self) {
            IOObjectRelease(self.0);
        }
    }

    impl Object {
        /// 並びから順に取り出す。
        fn each(&self) -> impl Iterator<Item = Object> {
            std::iter::from_fn(|| {
                Some(IOIteratorNext(self.0))
                    .filter(|next| *next != 0)
                    .map(Object)
            })
        }

        fn children(&self) -> Option<Object> {
            let mut plane = [0; 128];
            for (to, from) in plane.iter_mut().zip(kIOServicePlane.to_bytes()) {
                *to = from.cast_signed();
            }
            let mut found = 0;
            // SAFETY: 名前は 0 で終わり、書き込む先はどちらも生きている。
            let result =
                unsafe { IORegistryEntryGetChildIterator(self.0, &raw mut plane, &raw mut found) };
            (result == 0).then_some(Object(found))
        }

        fn id(&self) -> Option<u64> {
            let mut id = 0;
            // SAFETY: 書き込む先は生きている。
            let result = unsafe { IORegistryEntryGetRegistryEntryID(self.0, &raw mut id) };
            (result == 0).then_some(id)
        }

        fn property<T: ConcreteType>(&self, key: &'static str) -> Option<CFRetained<T>> {
            let key = CFString::from_static_str(key);
            // SAFETY: 名前は渡していて、置き場所を選ばなければ標準の所に作られる。
            let value = unsafe { IORegistryEntryCreateCFProperty(self.0, Some(&key), None, 0) };
            value?.downcast().ok()
        }
    }

    pub fn clients() -> Vec<Client> {
        let mut found = 0;
        // SAFETY: 名前は 0 で終わり、書き込む先は生きている。0 は標準の窓口を表す。
        let result = unsafe {
            let matching = IOServiceMatching(c"IOAccelerator".as_ptr());
            IOServiceGetMatchingServices(
                0,
                matching.map(|m| CFRetained::cast_unchecked(m)),
                &raw mut found,
            )
        };
        if result != 0 {
            return Vec::new();
        }
        let gpus = Object(found);
        let mut clients = Vec::new();
        for children in gpus.each().filter_map(|gpu| gpu.children()) {
            clients.extend(children.each().filter_map(|child| client(&child)));
        }
        clients
    }

    fn client(entry: &Object) -> Option<Client> {
        let usage: CFRetained<CFArray> = entry.property("AppUsage")?;
        // SAFETY: カーネルの値から作られる並びの中身は、どれも CFType になる。
        let usage: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(usage) };
        let used = usage.iter().filter_map(|one| time_in(&one)).sum();
        if used == 0 {
            return None;
        }
        // `pid 123, 名前` の形で入っている。
        let creator: CFRetained<CFString> = entry.property("IOUserClientCreator")?;
        let creator = creator.to_string();
        let (pid, _) = creator.strip_prefix("pid ")?.split_once(',')?;
        Some(Client {
            id: entry.id()?,
            pid: pid.parse().ok()?,
            used,
        })
    }

    fn time_in(usage: &CFType) -> Option<u64> {
        let usage = usage.downcast_ref::<CFDictionary>()?;
        // SAFETY: カーネルの値から作られる表は、名前が CFString、値が CFType になる。
        let usage = unsafe { &*std::ptr::from_ref(usage).cast::<CFDictionary<CFString, CFType>>() };
        let time = usage.get(&CFString::from_static_str("accumulatedGPUTime"))?;
        time.downcast_ref::<CFNumber>()?.as_i64()?.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn client(id: u64, pid: u32, used: u64) -> Client {
        Client { id, pid, used }
    }

    #[test]
    fn the_rate_is_how_much_was_used_since_the_last_reading() {
        let mut meter = GpuMeter::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        // それまでに使った分は、今の使用率ではない。
        meter.update(
            &[client(1, 10, 90_000 * MS), client(2, 20, 500 * MS)],
            at(0),
        );
        assert_eq!(meter.rate_of(10), 0.0);

        // 1つのプロセスの接続は、始まったばかりのものも足す。
        let now = [
            client(1, 10, 91_000 * MS),
            client(2, 20, 500 * MS),
            client(3, 10, 600 * MS),
        ];
        meter.update(&now, at(2));
        assert_eq!(meter.rate_of(10), 80.0);
        assert_eq!((meter.rate_of(20), meter.rate_of(30)), (0.0, 0.0));

        // 接続が閉じて合計が減っても、使ったことにはしない。
        meter.update(&[client(1, 10, 91_000 * MS)], at(4));
        assert_eq!(meter.rate_of(10), 0.0);
    }
}
