//! 接続ごとの通信量を、1往復ずつにまとめる。規則は specs/TrafficMeter.tla と specs/Traffic.tla
//!
//! OS が見せるのは、接続ができてからの合計だけ。1秒ごとの増えた分から、送って返ってくるまでを1つにする。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::Millis;

/// これより少ない通信は、接続を保つだけのものとして、往復の始まりにしない。
const SMALL: u64 = 100;
/// これ以上の送信は、受信の途中でも次の依頼とみなす。続きを受け取れることを知らせる送信は、これより小さい。
const LARGE: u64 = 1000;
/// 送信か通信がこれだけ途切れた後の送信を、次の往復とみなす。
const QUIET: Millis = 2_000;
/// 応答がこれだけ途切れたら、続きを待つのをやめる。
const PATIENCE: Millis = 60_000;
/// 1つの往復で覚える、通信量の移り変わりの数。超えたら、隣どうしをまとめる。
const MAX_SERIES: usize = 240;

/// 接続の両端。`tcp4 192.168.1.10:53639<->160.79.104.10:443` の形で見える
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Route {
    /// `tcp4`、`quic6` など
    pub protocol: String,
    pub local: String,
    /// 相手の IP アドレス
    pub address: String,
    pub port: String,
}

/// ある時点での、1つの接続の合計。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Counter {
    /// 見る間に開いて閉じた接続では、量だけが分かる
    pub route: Option<Route>,
    pub interface: String,
    pub sent: u64,
    pub received: u64,
    pub resent: u64,
    /// 往復にかかる時間（ミリ秒）
    pub rtt: Option<f32>,
}

/// ある時点での、1つのプロセスの合計。閉じた接続の分も入っている。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Usage {
    pub pid: u32,
    pub name: String,
    pub sent: u64,
    pub received: u64,
    pub connections: Vec<Counter>,
}

/// 前に見てから増えた分。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Flow {
    pub pid: u32,
    pub name: String,
    pub counter: Counter,
}

/// 合計から、前に見た後の分を取り出す。
#[derive(Debug, Default)]
pub struct Meter {
    /// 測り始めの値を見たか
    primed: bool,
    known: HashMap<u32, Known>,
}

/// 前に見た、1つのプロセスの合計。
#[derive(Debug, Default)]
struct Known {
    sent: u64,
    received: u64,
    connections: HashMap<Option<Route>, Counter>,
}

impl Known {
    /// 前に見た後の分を、接続ごとに分ける。
    fn grow(mut self, usage: Usage) -> (Self, Vec<Counter>) {
        let mut next = Self {
            sent: usage.sent,
            received: usage.received,
            connections: HashMap::with_capacity(usage.connections.len()),
        };
        // 閉じた接続は見えなくなるが、全体の合計には残る。
        let mut rest = Counter {
            sent: next.sent.saturating_sub(self.sent),
            received: next.received.saturating_sub(self.received),
            ..Counter::default()
        };
        let mut grown = Vec::new();
        for whole in usage.connections {
            let last = self.connections.remove(&whole.route).unwrap_or_default();
            let added = Counter {
                sent: whole.sent.saturating_sub(last.sent),
                received: whole.received.saturating_sub(last.received),
                resent: whole.resent.saturating_sub(last.resent),
                ..whole.clone()
            };
            rest.sent = rest.sent.saturating_sub(added.sent);
            rest.received = rest.received.saturating_sub(added.received);
            next.connections.insert(whole.route.clone(), whole);
            grown.push(added);
        }
        // 1つしかなかった接続が閉じたのなら、その接続の分だと分かる。
        let mut gone = self.connections.into_values();
        if let (Some(last), None, true) = (gone.next(), gone.next(), grown.is_empty()) {
            rest.route = last.route;
            rest.interface = last.interface;
        }
        grown.push(rest);
        grown.retain(|added| added.sent + added.received > 0);
        (next, grown)
    }
}

impl Meter {
    /// 測り始めの値は基準にするだけで、通信として数えない。その後に現れた接続は、始めから数える。
    pub fn read(&mut self, usages: Vec<Usage>) -> Vec<Flow> {
        let mut flows = Vec::new();
        let mut known = HashMap::with_capacity(usages.len());
        for mut usage in usages {
            let (pid, name) = (usage.pid, std::mem::take(&mut usage.name));
            let last = self.known.remove(&pid).unwrap_or_default();
            let (next, grown) = last.grow(usage);
            known.insert(pid, next);
            if self.primed {
                flows.extend(grown.into_iter().map(|counter| Flow {
                    pid,
                    name: name.clone(),
                    counter,
                }));
            }
        }
        self.known = known;
        self.primed = true;
        flows
    }
}

/// 通信したプロセスか、その親。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kin {
    pub pid: u32,
    pub name: String,
    pub started_at: Option<Millis>,
}

/// 送って返ってくるまでの、1つの接続の通信。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Trip {
    pub started_at: Millis,
    /// 最後に通信した時刻
    pub ended_at: Millis,
    pub sent: u64,
    pub received: u64,
    pub resent: u64,
    pub rtt: Option<f32>,
    pub route: Option<Route>,
    pub interface: String,
    /// 通信したプロセスから、ハーネスまで
    pub kin: Vec<Kin>,
    /// どの会話のものか。1つのプロセスでいくつもの会話を動かしていると、2つ以上になる
    pub owners: Vec<String>,
    pub series: Series,
}

/// 通信量の移り変わり。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Series {
    /// 1つの値が表す秒数
    pub step: u32,
    /// 送信と受信
    pub values: Vec<(u64, u64)>,
}

impl Series {
    /// 始めから `after` ミリ秒の値に足す。
    pub fn add(&mut self, after: Millis, sent: u64, received: u64) {
        self.step = self.step.max(1);
        let second = usize::try_from((after + 500) / 1000).unwrap_or_default();
        while second / self.step as usize >= MAX_SERIES {
            self.step *= 2;
            let pairs = self.values.chunks(2);
            let sum = |pair: &[(u64, u64)]| {
                pair.iter()
                    .fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1))
            };
            self.values = pairs.map(sum).collect();
        }
        let index = second / self.step as usize;
        if self.values.len() <= index {
            self.values.resize(index + 1, (0, 0));
        }
        self.values[index].0 += sent;
        self.values[index].1 += received;
    }
}

struct Open {
    trip: Trip,
    /// 最後に、次の依頼になる大きさの送信をした時刻
    asked_at: Millis,
}

/// 増えた分を、往復にまとめる。
#[derive(Default)]
pub struct Trips {
    open: HashMap<(u32, Option<Route>), Open>,
}

impl Trips {
    /// 増えた分を足す。次の往復が始まったときは、終わった往復を返す。
    ///
    /// `kin` は、往復が始まったときにだけ呼ぶ。
    pub fn add(&mut self, at: Millis, flow: Flow, kin: impl FnOnce() -> Vec<Kin>) -> Option<Trip> {
        let Flow { pid, counter, .. } = flow;
        let Counter { sent, received, .. } = counter;
        let is_small = sent < SMALL && received < SMALL;
        let key = (pid, counter.route.clone());
        let last = self.open.get_mut(&key);
        let begins = match &last {
            None => true,
            Some(open) => {
                let silence = at - open.trip.ended_at;
                silence > PATIENCE
                    // 閉じた接続の残りは、間が空けば別の接続のもの。
                    || (counter.route.is_none() && silence > QUIET)
                    || (sent >= SMALL && silence > QUIET)
                    || (sent >= LARGE && at - open.asked_at > QUIET)
            }
        };
        match last {
            Some(open) if !begins => {
                if is_small && at - open.trip.ended_at > QUIET {
                    return None;
                }
                open.trip.take(at, &counter);
                if sent >= LARGE {
                    open.asked_at = at;
                }
                None
            }
            _ if is_small => None,
            _ => {
                let mut trip = Trip {
                    started_at: at,
                    route: counter.route.clone(),
                    interface: counter.interface.clone(),
                    kin: kin(),
                    ..Trip::default()
                };
                trip.take(at, &counter);
                let open = Open { trip, asked_at: at };
                self.open.insert(key, open).map(|last| last.trip)
            }
        }
    }

    /// もう続きを待たない往復を返す。
    pub fn settle(&mut self, now: Millis) -> Vec<Trip> {
        self.take(|open| now - open.trip.ended_at > PATIENCE)
    }

    /// すべて終わらせる。測るのをやめるときに使う。
    pub fn finish(&mut self) -> Vec<Trip> {
        self.take(|_| true)
    }

    /// まだ続くかもしれない往復。
    pub fn open(&self) -> impl Iterator<Item = &Trip> {
        self.open.values().map(|open| &open.trip)
    }

    pub fn open_mut(&mut self) -> impl Iterator<Item = &mut Trip> {
        self.open.values_mut().map(|open| &mut open.trip)
    }

    fn take(&mut self, is_over: impl Fn(&Open) -> bool) -> Vec<Trip> {
        let over = self.open.extract_if(|_, open| is_over(open));
        over.map(|(_, open)| open.trip).collect()
    }
}

impl Trip {
    fn take(&mut self, at: Millis, counter: &Counter) {
        self.ended_at = at;
        self.sent += counter.sent;
        self.received += counter.received;
        self.resent += counter.resent;
        self.rtt = counter.rtt.or(self.rtt);
        self.series
            .add(at - self.started_at, counter.sent, counter.received);
    }

    /// `index` 秒目からを、別の往復として切り離す。1秒ごとの値があるものだけに使う。
    pub fn split_off(&mut self, index: usize) -> Self {
        let values = self.series.values.split_off(index);
        let sum = |values: &[(u64, u64)]| {
            let sent = values.iter().map(|value| value.0).sum();
            let received = values.iter().map(|value| value.1).sum();
            (sent, received)
        };
        let second = |index: usize| Millis::try_from(index).unwrap_or_default() * 1000;
        let (sent, received) = sum(&values);
        let rest = Self {
            started_at: self.started_at + second(index),
            sent,
            received,
            resent: 0,
            series: Series {
                values,
                ..self.series
            },
            ..self.clone()
        };
        let last = (self.series.values.iter()).rposition(|value| *value != (0, 0));
        self.ended_at = self.started_at + second(last.unwrap_or_default());
        (self.sent, self.received) = sum(&self.series.values);
        rest
    }

    /// 続きの往復を足す。
    pub fn join(&mut self, next: &Trip) {
        let step = Millis::from(next.series.step.max(1)) * 1000;
        let offset = next.started_at - self.started_at;
        for (index, (sent, received)) in (0..).zip(&next.series.values) {
            self.series
                .add((offset + step * index).max(0), *sent, *received);
        }
        self.ended_at = self.ended_at.max(next.ended_at);
        self.sent += next.sent;
        self.received += next.received;
        self.resent += next.resent;
        self.rtt = self.rtt.or(next.rtt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(port: u32) -> Route {
        Route {
            protocol: "tcp4".into(),
            local: format!("192.0.2.1:{port}"),
            address: "203.0.113.1".into(),
            port: "443".into(),
        }
    }

    fn usage(connections: &[(u32, u64, u64)]) -> Vec<Usage> {
        let connections = connections.iter().map(|(port, sent, received)| Counter {
            route: Some(route(*port)),
            sent: *sent,
            received: *received,
            ..Counter::default()
        });
        let connections: Vec<_> = connections.collect();
        vec![Usage {
            pid: 7,
            name: "claude".into(),
            sent: connections.iter().map(|one| one.sent).sum(),
            received: connections.iter().map(|one| one.received).sum(),
            connections,
        }]
    }

    fn amounts(flows: &[Flow]) -> Vec<(u64, u64)> {
        let amounts = flows
            .iter()
            .map(|flow| (flow.counter.sent, flow.counter.received));
        amounts.collect()
    }

    /// 閉じた接続の分も合計に入れる。
    fn with_closed(mut usages: Vec<Usage>, sent: u64, received: u64) -> Vec<Usage> {
        usages[0].sent += sent;
        usages[0].received += received;
        usages
    }

    #[test]
    fn only_what_was_added_after_the_start_is_counted() {
        let mut meter = Meter::default();
        assert!(meter.read(usage(&[(1, 900, 800)])).is_empty());
        let flows = meter.read(usage(&[(1, 950, 1000), (2, 30, 40)]));
        assert_eq!(amounts(&flows), [(50, 200), (30, 40)]);
        let closed = with_closed(usage(&[(1, 950, 1000)]), 30, 40);
        assert!(meter.read(closed).is_empty());
        // 同じ番号で開き直した接続も、始めから数える。
        let again = with_closed(usage(&[(2, 5, 6)]), 980, 1040);
        assert_eq!(amounts(&meter.read(again)), [(5, 6)]);
    }

    #[test]
    fn a_connection_that_came_and_went_unseen_still_has_an_amount() {
        let mut meter = Meter::default();
        meter.read(usage(&[(1, 900, 800)]));
        let flows = meter.read(with_closed(usage(&[(1, 950, 800)]), 611, 4902));
        assert_eq!(amounts(&flows), [(50, 0), (611, 4902)]);
        assert_eq!(flows[1].counter.route, None);
        // 始まってすぐに終わったプロセス。
        let ended = |sent| {
            let whole = Usage {
                pid: 8,
                sent,
                ..Usage::default()
            };
            vec![whole]
        };
        assert_eq!(amounts(&meter.read(ended(70))), [(70, 0)]);
    }

    #[test]
    fn a_process_that_ended_is_not_counted_again_while_it_is_shown() {
        let mut meter = Meter::default();
        meter.read(Vec::new());
        assert_eq!(meter.read(usage(&[(1, 100, 5000)])).len(), 1);
        // 最後に見た後の分は、1つしかなかった接続のものになる。
        let flows = meter.read(with_closed(usage(&[]), 120, 9000));
        assert_eq!(amounts(&flows), [(20, 4000)]);
        assert_eq!(flows[0].counter.route, Some(route(1)));
        for _ in 0..3 {
            assert!(meter.read(with_closed(usage(&[]), 120, 9000)).is_empty());
        }
    }

    /// `(秒, 送信, 受信)` の並びを往復にまとめ、`(始まり, 終わり, 送信, 受信)` にする。
    fn trips(flows: &[(Millis, u64, u64)]) -> Vec<(Millis, Millis, u64, u64)> {
        let mut trips = Trips::default();
        let mut found = Vec::new();
        for (second, sent, received) in flows {
            let flow = usage(&[(1, *sent, *received)]).remove(0);
            let flow = Flow {
                pid: flow.pid,
                name: flow.name,
                counter: flow.connections.into_iter().next().unwrap(),
            };
            found.extend(trips.add(second * 1000, flow, Vec::new));
        }
        found.extend(trips.finish());
        let shown = |trip: Trip| {
            let seconds = (trip.started_at / 1000, trip.ended_at / 1000);
            (seconds.0, seconds.1, trip.sent, trip.received)
        };
        found.into_iter().map(shown).collect()
    }

    #[test]
    fn a_reply_that_pauses_stays_with_its_request() {
        let flows = [(1, 9000, 0), (2, 500, 80), (9, 0, 4000), (10, 200, 900)];
        assert_eq!(trips(&flows), [(1, 10, 9700, 4980)]);
    }

    #[test]
    fn the_next_request_starts_a_new_trip() {
        let flows = [(1, 9000, 0), (3, 0, 700), (4, 5000, 0), (5, 0, 60)];
        assert_eq!(trips(&flows), [(1, 3, 9000, 700), (4, 5, 5000, 60)]);
        // 長い間をおいた後は、小さな依頼も分ける。
        let flows = [(1, 300, 700), (4, 300, 0), (5, 0, 60)];
        assert_eq!(trips(&flows), [(1, 1, 300, 700), (4, 5, 300, 60)]);
        // 送り続けている間は、1つのまま。
        let flows = [(1, 9000, 0), (2, 9000, 0), (4, 9000, 0)];
        assert_eq!(trips(&flows), [(1, 4, 27_000, 0)]);
    }

    #[test]
    fn what_closed_connections_left_is_not_joined_after_a_pause() {
        let mut trips = Trips::default();
        for (at, received) in [(1000, 3400), (2000, 200), (50_000, 3000)] {
            let counter = Counter {
                received,
                ..Counter::default()
            };
            let flow = Flow {
                pid: 1,
                name: String::new(),
                counter,
            };
            let over = trips.add(at, flow, Vec::new).map(|trip| trip.received);
            assert_eq!(over, (at == 50_000).then_some(3600));
        }
    }

    #[test]
    fn keeping_a_connection_alive_is_not_a_trip() {
        assert!(trips(&[(1, 40, 40), (31, 40, 40)]).is_empty());
        let flows = [(1, 300, 700), (31, 40, 40), (120, 0, 500)];
        assert_eq!(trips(&flows), [(1, 1, 300, 700), (120, 120, 0, 500)]);
    }

    #[test]
    fn a_long_series_gets_coarser() {
        let mut series = Series::default();
        for second in 0..1000 {
            series.add(second * 1000, 1, 2);
        }
        assert_eq!(series.step, 8);
        assert_eq!(series.values.len(), 125);
        assert_eq!(series.values[0], (8, 16));
    }

    #[test]
    fn a_trip_can_be_cut_at_a_second() {
        let series = Series {
            step: 1,
            values: vec![(900, 10), (0, 40), (0, 0), (300, 70)],
        };
        let mut first = Trip {
            started_at: 5000,
            ended_at: 8000,
            sent: 1200,
            received: 120,
            series,
            ..Trip::default()
        };
        let rest = first.split_off(3);
        let shown = |trip: &Trip| (trip.started_at, trip.ended_at, trip.sent, trip.received);
        assert_eq!(shown(&first), (5000, 6000, 900, 50));
        assert_eq!(shown(&rest), (8000, 8000, 300, 70));
        assert_eq!(rest.series.values, [(300, 70)]);
    }

    #[test]
    fn joined_trips_share_one_time_line() {
        let mut first = Trip {
            started_at: 1000,
            ..Trip::default()
        };
        let counter = Counter {
            sent: 5,
            ..Counter::default()
        };
        first.take(1000, &counter);
        let mut next = Trip {
            started_at: 4000,
            ..Trip::default()
        };
        next.take(4000, &counter);
        first.join(&next);
        assert_eq!((first.sent, first.ended_at), (10, 4000));
        assert_eq!(first.series.values, [(5, 0), (0, 0), (0, 0), (5, 0)]);
    }
}
