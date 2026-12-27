//! 測った通信を往復にまとめ、どのセッションのものかを決める。規則は specs/TrafficOwner.tla

use std::collections::HashMap;

use shoherd_adapters::Moment;
use shoherd_core::{Kin, Millis, Trip, Trips};

use crate::command::is_agent;

/// 会話ログは、少し遅れて見つかる。持ち主の分からない往復を、終わった後に残しておく時間と、
/// エージェントが動かした別のエージェントの往復を、動かした側のものにする前に待つ時間。
const HOLD: Millis = 15_000;
/// 終わったプロセスの持ち主を覚えておく時間。
const KEEP: Millis = 20_000;
/// 親をたどれなかった往復の持ち主を、コマンドの文から探す時間。
const FRESH: Millis = 10_000;

/// プロセスが動いているセッション。
#[derive(Clone)]
pub struct Runner {
    pub id: String,
    pub pid: u32,
    pub is_busy: bool,
    pub last_io: Millis,
}

struct Owner {
    sessions: Vec<String>,
    seen_at: Millis,
}

#[derive(Default)]
pub struct Recorder {
    trips: Trips,
    /// 終わったが、まだ持ち主の分からない往復
    closed: Vec<Trip>,
    owners: HashMap<u32, Owner>,
}

impl Recorder {
    /// 測った分を、往復にまとめる。
    pub fn read(&mut self, moments: Vec<Moment>) {
        for moment in moments {
            // 測り直すと、前の接続の続きは分からない。
            if moment.is_first {
                self.closed.extend(self.trips.finish());
            }
            for flow in moment.flows {
                let pid = flow.pid;
                let kin = || moment.kin.get(&pid).map(|kin| kin.to_vec());
                let ended = (self.trips).add(moment.at, flow, || kin().unwrap_or_default());
                self.closed.extend(ended);
            }
        }
    }

    /// 今のセッションに合わせて持ち主を決め、終わった往復のうち、保存するものを返す。
    ///
    /// `guess` は、親をたどれなかった往復の持ち主を、ほかの方法で探す。
    pub fn settle(
        &mut self,
        runners: &[Runner],
        now: Millis,
        mut guess: impl FnMut(&Trip) -> Option<(String, Kin)>,
    ) -> Vec<Trip> {
        self.watch(runners, now);
        self.closed.extend(self.trips.settle(now));
        let owners = &self.owners;
        for trip in self.trips.open_mut().chain(&mut self.closed) {
            decide(trip, owners, now, &mut guess);
        }
        let owned = self.closed.extract_if(.., |trip| !trip.owners.is_empty());
        let owned = owned.collect();
        self.closed.retain(|trip| now - trip.ended_at < HOLD);
        owned
    }

    /// 測るのをやめる。続いている往復も終わらせる。
    pub fn finish(&mut self) -> Vec<Trip> {
        let mut rest = std::mem::take(&mut self.closed);
        rest.extend(self.trips.finish());
        rest.retain(|trip| !trip.owners.is_empty());
        rest
    }

    /// まだ保存していない、そのセッションの往復。
    pub fn open_of(&self, id: &str) -> Vec<Trip> {
        let trips = self.trips.open();
        let own = trips.filter(|trip| trip.owners.iter().any(|owner| owner == id));
        own.cloned().collect()
    }

    fn watch(&mut self, runners: &[Runner], now: Millis) {
        let mut found: HashMap<u32, Vec<&Runner>> = HashMap::new();
        for runner in runners {
            found.entry(runner.pid).or_default().push(runner);
        }
        for (pid, mut runners) in found {
            // どれも処理していなければ、最後に動いたもの。
            let last = runners.iter().map(|runner| runner.last_io).max();
            let is_any_busy = runners.iter().any(|runner| runner.is_busy);
            runners.retain(|runner| match is_any_busy {
                true => runner.is_busy,
                false => Some(runner.last_io) == last,
            });
            let owner = Owner {
                sessions: runners.iter().map(|runner| runner.id.clone()).collect(),
                seen_at: now,
            };
            self.owners.insert(pid, owner);
        }
        self.owners.retain(|_, owner| now - owner.seen_at < KEEP);
    }
}

/// 一度決めた持ち主は変えない。
fn decide(
    trip: &mut Trip,
    owners: &HashMap<u32, Owner>,
    now: Millis,
    guess: &mut impl FnMut(&Trip) -> Option<(String, Kin)>,
) {
    if !trip.owners.is_empty() {
        return;
    }
    // エージェントが別のエージェントを動かしていれば、近いほうのものになる。
    let nearest = trip
        .kin
        .iter()
        .position(|kin| owners.contains_key(&kin.pid));
    if let Some(index) = nearest {
        let is_nested = trip.kin[..index].iter().any(|kin| is_agent(&kin.name));
        if is_nested && now - trip.started_at < HOLD {
            return;
        }
        trip.owners
            .clone_from(&owners[&trip.kin[index].pid].sessions);
        trip.kin.truncate(index + 1);
        return;
    }
    let is_lost = trip.kin.len() == 1 && trip.kin[0].started_at.is_none();
    if is_lost
        && now - trip.ended_at < FRESH
        && let Some((id, harness)) = guess(trip)
    {
        trip.owners = vec![id];
        trip.kin.push(harness);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shoherd_core::{Counter, Flow, Route};
    use std::sync::Arc;

    fn runner(id: &str, pid: u32, is_busy: bool, last_io: Millis) -> Runner {
        Runner {
            id: id.into(),
            pid,
            is_busy,
            last_io,
        }
    }

    fn kin(pid: u32) -> Kin {
        Kin {
            pid,
            name: format!("p{pid}"),
            started_at: Some(1),
        }
    }

    /// `kin` の先頭のプロセスが、`at` に依頼を送った。
    fn moment(at: Millis, kin: &[Kin]) -> Moment {
        let pid = kin[0].pid;
        let counter = Counter {
            route: Some(Route {
                local: format!("192.0.2.1:{pid}"),
                ..Route::default()
            }),
            sent: 5000,
            ..Counter::default()
        };
        let name = kin[0].name.clone();
        Moment {
            at,
            flows: vec![Flow { pid, name, counter }],
            kin: HashMap::from([(pid, Arc::from(kin))]),
            is_first: false,
        }
    }

    fn saved(trips: &[Trip]) -> Vec<(Vec<&str>, usize)> {
        let trips = trips.iter();
        trips
            .map(|trip| {
                let owners = trip.owners.iter().map(String::as_str);
                (owners.collect(), trip.kin.len())
            })
            .collect()
    }

    #[test]
    fn a_child_belongs_to_the_nearest_agent() {
        let mut recorder = Recorder::default();
        recorder.read(vec![moment(0, &[kin(9), kin(8), kin(7), kin(1)])]);
        let sessions = [runner("outer", 7, true, 0), runner("inner", 8, true, 0)];
        assert!(recorder.settle(&sessions, 1000, |_| None).is_empty());
        assert_eq!(recorder.open_of("inner").len(), 1);
        assert!(recorder.open_of("outer").is_empty());
        assert_eq!(saved(&recorder.finish()), [(vec!["inner"], 2)]);
        assert!(recorder.finish().is_empty(), "二重に保存しない");
    }

    #[test]
    fn an_agent_started_by_another_waits_for_its_own_session() {
        let agent = Kin {
            name: "agy".into(),
            ..kin(8)
        };
        let outer = [runner("outer", 7, true, 0)];
        let both = [outer[0].clone(), runner("inner", 8, true, 0)];
        let mut recorder = Recorder::default();
        recorder.read(vec![moment(0, &[agent.clone(), kin(9), kin(7)])]);
        assert!(recorder.settle(&outer, 4000, |_| None).is_empty());
        recorder.settle(&both, 6000, |_| None);
        assert_eq!(saved(&recorder.finish()), [(vec!["inner"], 1)]);

        // 会話ログを作らないものは、動かした側のものにする。
        let mut recorder = Recorder::default();
        recorder.read(vec![moment(0, &[agent, kin(9), kin(7)])]);
        recorder.settle(&outer, 14_000, |_| None);
        assert!(recorder.open_of("outer").is_empty());
        recorder.settle(&outer, 15_000, |_| None);
        assert_eq!(saved(&recorder.finish()), [(vec!["outer"], 3)]);
    }

    #[test]
    fn a_shared_process_belongs_to_those_at_work() {
        let mut recorder = Recorder::default();
        let sessions = [
            runner("a", 7, true, 1),
            runner("b", 7, true, 2),
            runner("c", 7, false, 3),
        ];
        recorder.read(vec![moment(0, &[kin(7)])]);
        recorder.settle(&sessions, 1000, |_| None);
        assert_eq!(saved(&recorder.finish()), [(vec!["a", "b"], 1)]);
        recorder.read(vec![moment(5000, &[kin(7)])]);
        recorder.settle(&sessions[1..], 6000, |_| None);
        assert_eq!(saved(&recorder.finish()), [(vec!["b"], 1)]);
        let idle = sessions.map(|runner| Runner {
            is_busy: false,
            ..runner
        });
        recorder.read(vec![moment(9000, &[kin(7)])]);
        recorder.settle(&idle, 9500, |_| None);
        assert_eq!(saved(&recorder.finish()), [(vec!["c"], 1)]);
    }

    #[test]
    fn a_trip_waits_for_its_session_but_not_forever() {
        let sessions = [runner("late", 7, true, 0)];
        let first = || Moment {
            is_first: true,
            ..Moment::default()
        };
        let mut recorder = Recorder::default();
        recorder.read(vec![moment(0, &[kin(7)]), first()]);
        assert!(recorder.settle(&[], 5000, |_| None).is_empty());
        let found = recorder.settle(&sessions, 10_000, |_| None);
        assert_eq!(saved(&found), [(vec!["late"], 1)]);

        // 終わったプロセスの持ち主も、しばらくは覚えている。
        recorder.read(vec![moment(11_000, &[kin(7)]), first()]);
        assert_eq!(recorder.settle(&[], 20_000, |_| None).len(), 1);

        recorder.read(vec![moment(50_000, &[kin(7)]), first()]);
        assert!(recorder.settle(&[], 66_000, |_| None).is_empty());
        assert!(recorder.settle(&sessions, 67_000, |_| None).is_empty());
    }

    #[test]
    fn a_process_that_ended_at_once_is_found_by_its_command() {
        let lost = Kin {
            started_at: None,
            ..kin(9)
        };
        let mut recorder = Recorder::default();
        recorder.read(vec![moment(0, &[lost])]);
        recorder.settle(&[], 1000, |trip| {
            (trip.kin[0].name == "p9").then(|| ("a".to_owned(), kin(7)))
        });
        assert_eq!(saved(&recorder.finish()), [(vec!["a"], 2)]);
        // 親が分かっているものは、文からは探さない。
        recorder.read(vec![moment(0, &[kin(9), kin(1)])]);
        recorder.settle(&[], 1000, |_| panic!("探した"));
    }
}
