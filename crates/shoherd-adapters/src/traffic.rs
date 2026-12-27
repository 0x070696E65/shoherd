//! 接続ごとの通信量。macOS に入っている `nettop` に、1秒ごとに数えさせる。
//!
//! 管理者の権限は要らない。通信の中身は分からない。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use shoherd_core::{Counter, Flow, Kin, Meter, Millis, Route, Usage};

/// ある1秒に増えた通信。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Moment {
    pub at: Millis,
    pub flows: Vec<Flow>,
    /// 通信したプロセスから、親をたどったもの。すぐに終わったプロセスは、自分だけになる
    pub kin: HashMap<u32, Arc<[Kin]>>,
    /// 測り直した最初か。前の接続の続きは分からない
    pub is_first: bool,
}

/// 通信量の測り方。テストでは固定の値に差し替える。
pub trait TrafficSource: Send + Sync {
    /// 測り始める。すでに測っていれば続ける。測れない環境では `false`
    fn start(&self) -> bool;
    fn stop(&self);
    /// 前に取り出した後の通信を、古い順に取り出す。
    fn take(&self) -> Vec<Moment>;
}

/// 取り出されないまま溜めておく数。
const MAX_WAITING: usize = 600;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `nettop` の行を読み、増えた分にする。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Reader {
    meter: Meter,
    kin: HashMap<u32, Arc<[Kin]>>,
    usages: Vec<Usage>,
    /// 読んでいる途中の値を測った時刻
    at: Option<Millis>,
    is_first: bool,
    lineage: fn(u32, &str) -> Vec<Kin>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Reader {
    fn new(lineage: fn(u32, &str) -> Vec<Kin>) -> Self {
        Self {
            meter: Meter::default(),
            kin: HashMap::new(),
            usages: Vec::new(),
            at: None,
            is_first: true,
            lineage,
        }
    }

    /// 次の1秒の見出しが来たら、前の1秒の分を返す。
    fn push(&mut self, line: &str, now: Millis) -> Option<Moment> {
        // 名前に `,` が入っていても、ほかの列を読めるように後ろから区切る。
        let line = line.trim_end();
        let line = line.strip_suffix(',').unwrap_or(line);
        let mut columns = line.rsplitn(7, ',');
        let mut column = || columns.next().unwrap_or_default();
        let (rtt, resent, sent, received) = (column(), column(), column(), column());
        let (_state, interface, rest) = (column(), column(), column());
        let (time, name) = rest.split_once(',').unwrap_or_default();
        if time == "time" {
            return self.at.replace(now).map(|at| self.finish(at));
        }
        let number = |text: &str| text.parse().unwrap_or_default();
        if let Some(route) = route(name) {
            if let Some(usage) = self.usages.last_mut() {
                usage.connections.push(Counter {
                    route: Some(route),
                    interface: interface.to_owned(),
                    sent: number(sent),
                    received: number(received),
                    resent: number(resent),
                    rtt: rtt.trim_end_matches(" ms").parse().ok(),
                });
            }
        } else if let Some((name, pid)) = name.rsplit_once('.')
            && let Ok(pid) = pid.parse()
        {
            // すぐに終わるプロセスがあるので、見えたらすぐに親をたどる。
            let lineage = self.lineage;
            (self.kin.entry(pid)).or_insert_with(|| lineage(pid, name).into());
            self.usages.push(Usage {
                pid,
                name: name.to_owned(),
                sent: number(sent),
                received: number(received),
                connections: Vec::new(),
            });
        }
        None
    }

    fn finish(&mut self, at: Millis) -> Moment {
        let usages = std::mem::take(&mut self.usages);
        self.kin
            .retain(|pid, _| usages.iter().any(|usage| usage.pid == *pid));
        let mut flows = self.meter.read(usages);
        // 相手を決めずに受けるだけのもの。
        flows.retain(|flow| (flow.counter.route.as_ref()).is_none_or(|route| route.address != "*"));
        let kin = flows.iter().filter_map(|flow| {
            let kin = self.kin.get(&flow.pid)?;
            Some((flow.pid, Arc::clone(kin)))
        });
        Moment {
            at,
            kin: kin.collect(),
            flows,
            is_first: std::mem::take(&mut self.is_first),
        }
    }
}

/// `tcp4 192.0.2.1:50000<->203.0.113.1:443` の形。IPv6 では、最後の `.` の後がポートになる。
fn route(text: &str) -> Option<Route> {
    let (protocol, ends) = text.split_once(' ')?;
    if !["tcp", "udp", "quic"]
        .iter()
        .any(|name| protocol.starts_with(name))
    {
        return None;
    }
    let (local, remote) = ends.split_once("<->")?;
    let mark = if protocol.ends_with('6') { '.' } else { ':' };
    let (address, port) = remote.rsplit_once(mark)?;
    // `fe80::1%en0` のように、どの口から出るかが付くことがある。
    let address = address.split('%').next().unwrap_or(address);
    Some(Route {
        protocol: protocol.to_owned(),
        local: local.to_owned(),
        address: address.to_owned(),
        port: port.to_owned(),
    })
}

#[derive(Default)]
struct Shared {
    waiting: Mutex<Vec<Moment>>,
}

impl Shared {
    fn add(&self, moment: Moment) {
        let mut waiting = lock(&self.waiting);
        if waiting.len() < MAX_WAITING {
            waiting.push(moment);
        }
    }
}

#[derive(Default)]
pub struct SystemTraffic {
    shared: Arc<Shared>,
    #[cfg(target_os = "macos")]
    running: Mutex<nettop::Running>,
}

impl TrafficSource for SystemTraffic {
    #[cfg(target_os = "macos")]
    fn start(&self) -> bool {
        lock(&self.running).start(&self.shared)
    }

    #[cfg(not(target_os = "macos"))]
    fn start(&self) -> bool {
        false
    }

    fn stop(&self) {
        #[cfg(target_os = "macos")]
        lock(&self.running).stop();
    }

    fn take(&self) -> Vec<Moment> {
        std::mem::take(&mut *lock(&self.shared.waiting))
    }
}

#[cfg(target_os = "macos")]
mod nettop {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{Reader, Shared};
    use crate::process::kin_of;

    /// すぐに終わってしまうときに、動かし直すまでの時間。
    const REST: Duration = Duration::from_secs(30);

    #[derive(Default)]
    pub struct Running {
        /// 標準入力を閉じると終わる。このアプリが強制的に終わらせられても、残らない
        child: Option<(Child, ChildStdin)>,
        started_at: Option<Instant>,
    }

    impl Running {
        pub fn start(&mut self, shared: &Arc<Shared>) -> bool {
            if let Some((child, _)) = &mut self.child {
                if matches!(child.try_wait(), Ok(None)) {
                    return true;
                }
                self.child = None;
            }
            if self.started_at.is_some_and(|at| at.elapsed() < REST) {
                return false;
            }
            self.started_at = Some(Instant::now());
            self.child = spawn(shared);
            self.child.is_some()
        }

        pub fn stop(&mut self) {
            if let Some((mut child, _)) = self.child.take() {
                let _ = child.kill();
                let _ = child.wait();
                self.started_at = None;
            }
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn spawn(shared: &Arc<Shared>) -> Option<(Child, ChildStdin)> {
        let columns = "time,interface,state,bytes_in,bytes_out,re-tx,rtt_avg";
        let mut child = Command::new("/usr/bin/nettop")
            .args(["-L", "0", "-s", "1", "-n", "-x", "-t", "external", "-J"])
            .arg(columns)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let (input, output) = child.stdin.take().zip(child.stdout.take())?;
        let shared = Arc::clone(shared);
        let reading = thread::Builder::new().name("traffic".into());
        reading.spawn(move || read(output, &shared)).ok()?;
        Some((child, input))
    }

    fn read(output: ChildStdout, shared: &Shared) {
        let mut reader = Reader::new(kin_of);
        let mut output = BufReader::new(output);
        let mut line = String::new();
        while output.read_line(&mut line).is_ok_and(|size| size > 0) {
            let now = jiff::Timestamp::now().as_millisecond();
            if let Some(moment) = reader.push(&line, now) {
                shared.add(moment);
            }
            line.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "time,,interface,state,bytes_in,bytes_out,re-tx,rtt_avg,";

    fn lineage(pid: u32, name: &str) -> Vec<Kin> {
        let kin = |pid, name: &str| Kin {
            pid,
            name: name.into(),
            started_at: Some(5),
        };
        vec![kin(pid, name), kin(1, "launchd")]
    }

    fn read(samples: &[&str]) -> Vec<Moment> {
        let mut reader = Reader::new(lineage);
        let mut moments = Vec::new();
        for (at, sample) in (0..).zip(samples) {
            moments.extend(reader.push(HEADER, at * 1000));
            for line in sample.lines() {
                moments.extend(reader.push(line, at * 1000 + 5));
            }
        }
        moments
    }

    #[test]
    fn only_what_was_added_in_a_second_is_taken() {
        let first = "\
12:00:00.1,claude.70,,,100,900,0,,
12:00:00.1,tcp4 192.0.2.1:50000<->203.0.113.1:443,en0,Established,100,900,0,54.09 ms,";
        let second = "\
12:00:01.1,claude.70,,,300,2900,4,,
12:00:01.1,tcp4 192.0.2.1:50000<->203.0.113.1:443,en0,Established,300,2900,4,12.50 ms,
12:00:01.1,udp4 *:5353<->*:*,en0,,900,0,,,
12:00:01.1,my.tool, v2.71,,,20,80,0,,
12:00:01.1,tcp6 2001:db8::1%en0.50001<->2001:db8::2%en0.443,en0,SynSent,20,80,,,";
        let moments = read(&[first, second, ""]);
        assert_eq!(moments.len(), 2);
        assert!(moments[0].is_first && moments[0].flows.is_empty());
        assert_eq!((moments[1].at, moments[1].is_first), (1000, false));
        let flows = &moments[1].flows;
        assert_eq!(flows.len(), 2);
        let expected = Counter {
            route: Some(Route {
                protocol: "tcp4".into(),
                local: "192.0.2.1:50000".into(),
                address: "203.0.113.1".into(),
                port: "443".into(),
            }),
            interface: "en0".into(),
            sent: 2000,
            received: 200,
            resent: 4,
            rtt: Some(12.5),
        };
        assert_eq!(flows[0].counter, expected);
        assert_eq!((flows[1].pid, flows[1].name.as_str()), (71, "my.tool, v2"));
        let route = flows[1].counter.route.as_ref().unwrap();
        assert_eq!((&*route.address, &*route.port), ("2001:db8::2", "443"));
        assert_eq!(moments[1].kin[&71].len(), 2);
    }

    /// 本物の `nettop` が動き、止めれば終わる。
    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_tool_is_understood() {
        let traffic = SystemTraffic::default();
        assert!(traffic.start() && traffic.start());
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut moments = Vec::new();
        while moments.len() < 2 && std::time::Instant::now() < limit {
            std::thread::sleep(std::time::Duration::from_millis(100));
            moments.extend(traffic.take());
        }
        traffic.stop();
        assert!(moments.len() >= 2, "読めない");
        assert!(moments[0].is_first && !moments[1].is_first);
    }
}
