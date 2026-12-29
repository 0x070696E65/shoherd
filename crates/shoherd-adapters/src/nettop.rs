//! macOS に入っている `nettop` に、1秒ごとに通信量を数えさせる。
//!
//! 管理者の権限は要らない。通信の中身は分からない。

use std::collections::HashMap;
use std::sync::Arc;

use shoherd_core::{Counter, Kin, Meter, Millis, Route, Usage};

use crate::traffic::Moment;

#[cfg(target_os = "macos")]
pub use system::SystemTraffic;

/// `nettop` の行を読み、増えた分にする。
struct Reader {
    meter: Meter,
    kin: HashMap<u32, Arc<[Kin]>>,
    usages: Vec<Usage>,
    /// 読んでいる途中の値を測った時刻
    at: Option<Millis>,
    is_first: bool,
    lineage: fn(u32, &str) -> Vec<Kin>,
}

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

#[cfg(target_os = "macos")]
mod system {
    use std::fs::File;
    use std::io::{self, BufRead, BufReader};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread;
    use std::time::{Duration, Instant};

    use rustix::process::{ioctl_tiocsctty, setsid};

    use super::Reader;
    use crate::process::kin_of;
    use crate::terminal::open_terminal;
    use crate::traffic::{Moment, TrafficSource};

    /// 取り出されないまま溜めておく数。
    const MAX_WAITING: usize = 600;
    /// すぐに終わってしまうときに、動かし直すまでの時間。
    const REST: Duration = Duration::from_secs(30);

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[derive(Default)]
    pub struct SystemTraffic {
        waiting: Arc<Mutex<Vec<Moment>>>,
        running: Mutex<Running>,
    }

    impl TrafficSource for SystemTraffic {
        fn start(&self) -> bool {
            lock(&self.running).start(&self.waiting)
        }

        fn stop(&self) {
            lock(&self.running).stop();
        }

        fn take(&self) -> Vec<Moment> {
            std::mem::take(&mut *lock(&self.waiting))
        }
    }

    #[derive(Default)]
    struct Running {
        /// 標準入力を閉じると止まるので、開いたまま持つ
        child: Option<(Child, ChildStdin)>,
        started_at: Option<Instant>,
    }

    impl Running {
        fn start(&mut self, waiting: &Arc<Mutex<Vec<Moment>>>) -> bool {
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
            self.child = spawn(waiting).ok();
            self.child.is_some()
        }

        fn stop(&mut self) {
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

    fn spawn(waiting: &Arc<Mutex<Vec<Moment>>>) -> io::Result<(Child, ChildStdin)> {
        let columns = "time,interface,state,bytes_in,bytes_out,re-tx,rtt_avg";
        // パイプでは何秒分かをまとめて出すので、すぐに終わるプロセスの親をたどれない。端末なら、すぐに出す。
        let (output, terminal) = open_terminal()?;
        let mut command = Command::new("/usr/bin/nettop");
        command
            .args(["-L", "0", "-s", "1", "-n", "-x", "-t", "external", "-J"])
            .arg(columns)
            .stdin(Stdio::piped())
            .stdout(terminal)
            .stderr(Stdio::null());
        end_with_terminal(&mut command);
        let mut child = command.spawn()?;
        // 端末の口が残っていると、`nettop` が終わっても読み終わらない。
        drop(command);
        let waiting = Arc::clone(waiting);
        let reading = thread::Builder::new().name("traffic".into());
        reading.spawn(move || read(output, &waiting))?;
        let input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
        Ok((child, input))
    }

    /// 標準出力の端末が閉じたら、OS に終わらせてもらう。このアプリが強制的に終わらせられても残らない。
    fn end_with_terminal(command: &mut Command) {
        // SAFETY: 呼ぶのは、fork した後に使ってよいシステムコールだけ。
        unsafe {
            command.pre_exec(|| {
                // `nohup` などから起動されていると、端末が閉じた知らせを無視する設定を引き継いでいる。
                if libc::signal(libc::SIGHUP, libc::SIG_DFL) == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
                setsid()?;
                Ok(ioctl_tiocsctty(rustix::stdio::stdout())?)
            });
        }
    }

    fn read(output: File, waiting: &Mutex<Vec<Moment>>) {
        let mut reader = Reader::new(kin_of);
        let mut output = BufReader::new(output);
        let mut line = String::new();
        while output.read_line(&mut line).is_ok_and(|size| size > 0) {
            let now = jiff::Timestamp::now().as_millisecond();
            if let Some(moment) = reader.push(&line, now) {
                let mut waiting = lock(waiting);
                if waiting.len() < MAX_WAITING {
                    waiting.push(moment);
                }
            }
            line.clear();
        }
    }

    /// `nohup` などから起動されたアプリが強制的に終わらせられても、動かしたものは残らない。
    #[cfg(test)]
    #[test]
    fn nothing_is_left_when_the_terminal_closes() {
        let (output, terminal) = open_terminal().unwrap();
        let mut command = Command::new("/bin/sleep");
        command.arg("60").stdout(terminal);
        // SAFETY: `signal` は fork した後に使ってよい。
        unsafe {
            command.pre_exec(|| {
                libc::signal(libc::SIGHUP, libc::SIG_IGN);
                Ok(())
            });
        }
        end_with_terminal(&mut command);
        let mut child = command.spawn().unwrap();
        drop(command);
        assert!(child.try_wait().unwrap().is_none());
        drop(output);
        let limit = Instant::now() + Duration::from_secs(10);
        while child.try_wait().unwrap().is_none() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(20));
        }
        let ended = child.try_wait().unwrap();
        let _ = child.kill();
        let _ = child.wait();
        assert!(ended.is_some(), "残っている");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::traffic::TrafficSource;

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
        assert!(moments[1].at - moments[0].at > 500, "まとめて届いた");
    }
}
