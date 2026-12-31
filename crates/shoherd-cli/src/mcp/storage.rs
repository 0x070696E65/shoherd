//! 容量の計測。10秒以上かかることがあるので、裏で続け、終わらなければもう一度呼んでもらう。
//! 規則は specs/Measure.tla

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use shoherd_adapters::give_back_memory;
use shoherd_core::{DiskEntry, DiskLock, DiskReport, DiskView, Progress};

use super::lists::{Page, answer, time};
use super::{Answer, asked, open};
use crate::app::{App, Failure};

/// Codex は、始めの設定では道具の答えを60秒しか待たない。
const PATIENCE: Duration = Duration::from_secs(40);
/// 続きを取る間に、並びが変わらないようにする。画面が測り直す間隔と同じ。
const REUSE: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct Measuring {
    state: Mutex<State>,
    finished: Condvar,
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    last: Option<Last>,
}

/// 調べている途中のもの。
struct Running {
    /// 進み具合を聞く相手。まだ始まっていなければ `None`
    app: Option<Arc<App>>,
}

struct Last {
    at: Instant,
    report: Result<Arc<DiskReport>, String>,
    /// 一度でも渡したか
    given: bool,
}

/// 途中で失敗しても、「調べている途中」のまま残さない。
struct Finish<'a> {
    measuring: &'a Measuring,
    report: Result<Arc<DiskReport>, String>,
}

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        let mut state = self.measuring.lock();
        state.running = None;
        state.last = Some(Last {
            at: Instant::now(),
            report: self.report.clone(),
            given: false,
        });
        self.measuring.finished.notify_all();
    }
}

enum Outcome {
    Measured(Arc<DiskReport>),
    /// まだ終わらない
    Waiting(Option<Progress>),
}

impl Measuring {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 測り直しを頼まれても、待っている間に終わったものがあれば、それを渡す。
    /// 頼まれるたびに始めからにすると、待ちきれなかった相手には、いつまでも渡せない。
    fn get(
        self: &Arc<Self>,
        again: bool,
        patience: Duration,
        measure: impl FnOnce(&dyn Fn(Arc<App>)) -> Result<DiskReport, String> + Send + 'static,
    ) -> Result<Outcome, String> {
        let mut state = self.lock();
        let is_usable = |last: &Last| {
            last.report.is_ok() && last.at.elapsed() < REUSE && !(again && last.given)
        };
        if state.running.is_none() && !state.last.as_ref().is_some_and(is_usable) {
            state.running = Some(Running { app: None });
            state.last = None;
            let measuring = Arc::clone(self);
            thread::spawn(move || {
                let mut finish = Finish {
                    measuring: &measuring,
                    report: Err("measuring stopped halfway".into()),
                };
                let tell = |app| {
                    if let Some(running) = &mut measuring.lock().running {
                        running.app = Some(app);
                    }
                };
                finish.report = measure(&tell).map(Arc::new);
                drop(finish);
                give_back_memory();
            });
        }
        let is_running = |state: &mut State| state.running.is_some();
        let waited = self
            .finished
            .wait_timeout_while(state, patience, is_running);
        let (mut state, _) = waited.unwrap_or_else(PoisonError::into_inner);
        if let Some(running) = &state.running {
            let app = running.app.clone();
            drop(state);
            let progress = app.and_then(|app| app.api.disk_progress(DiskView::Storage));
            return Ok(Outcome::Waiting(progress));
        }
        let last = state.last.as_mut().ok_or("nothing was measured")?;
        last.given = true;
        last.report.clone().map(Outcome::Measured)
    }
}

pub fn list(measuring: &Arc<Measuring>, asked: &asked::Storage) -> Answer {
    let again = asked.remeasure.unwrap_or(false);
    let outcome = measuring.get(again, PATIENCE, |tell| {
        let app = Arc::new(open().map_err(|failure| failure.message)?);
        tell(Arc::clone(&app));
        let mut report = app.api.disk(DiskView::Storage);
        // 返さない内訳は、次に呼ばれるまで持っておかない。
        for entry in &mut report.entries {
            entry.parts = Vec::new();
        }
        Ok(report)
    });
    let report = match outcome.map_err(|error| Failure::new("failed", error))? {
        Outcome::Measured(report) => report,
        Outcome::Waiting(progress) => {
            let progress = progress.filter(|one| one.total > 0);
            let progress = progress.map(|one| format!("{} of {} places", one.done, one.total));
            return answer(json!({
                "measuring": true,
                "done": progress,
                "more": "Still measuring. Call get_storage again with the same arguments to keep waiting.",
            }));
        }
    };
    let tool = asked.tool.as_ref().map(|one| one.0);
    let is_wanted = |entry: &&DiskEntry| tool.is_none_or(|tool| tool == entry.source);
    let entries: Vec<_> = report.entries.iter().filter(is_wanted).collect();
    let bytes: u64 = entries.iter().map(|entry| entry.bytes).sum();
    let count = entries.len();
    let page = Page::new(asked.limit, asked.offset);
    let rows: Vec<_> = page
        .of(entries)
        .into_iter()
        .map(|entry| {
            json!({
                "path": entry.path.as_ref().unwrap_or(&entry.location),
                "tool": entry.source.key(),
                "kind": entry.kind,
                // 作り直せるものか、作業ツリーかで、消してよいかが変わる。
                "folder": entry.folder,
                "note": note(entry),
                "session": entry.title,
                "bytes": entry.bytes,
                "modified": entry.modified_at.and_then(time),
            })
        })
        .collect();
    let shown = rows.len();
    let body = json!({
        "entries": rows,
        "bytes": bytes,
        "measuredAt": report.measured_at.and_then(time),
        "diskFreeBytes": report.free,
        "diskBytes": report.total,
    });
    answer(page.close(body, shown, count))
}

fn note(entry: &DiskEntry) -> Option<&'static str> {
    match entry.lock? {
        DiskLock::Database => Some("A database the tool needs. Deleting it breaks the tool."),
        DiskLock::Managed => Some("The tool manages this itself."),
        DiskLock::OneByOne => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};

    use super::*;

    const SOON: Duration = Duration::from_millis(20);
    const LONG: Duration = Duration::from_secs(30);

    /// 送られた数を、空き容量に入れて終わる計測。
    fn slow(
        started: &Sender<Sender<u64>>,
    ) -> impl FnOnce(&dyn Fn(Arc<App>)) -> Result<DiskReport, String> + use<> {
        let started = started.clone();
        move |_| {
            let (end, ended) = channel();
            started.send(end).unwrap();
            Ok(DiskReport {
                free: Some(ended.recv().map_err(|error| error.to_string())?),
                ..DiskReport::default()
            })
        }
    }

    fn free(outcome: Result<Outcome, String>) -> Option<u64> {
        match outcome.unwrap() {
            Outcome::Measured(report) => report.free,
            Outcome::Waiting(_) => None,
        }
    }

    /// specs/Measure.tla の OneAtATime、NotStale、EveryoneIsAnswered。
    #[test]
    fn an_impatient_caller_gets_the_answer_by_calling_again() {
        let measuring = Arc::<Measuring>::default();
        let (started, starts) = channel();
        let get = |again, patience| measuring.get(again, patience, slow(&started));

        assert_eq!(free(get(true, SOON)), None);
        assert_eq!(free(get(true, SOON)), None);
        let end = starts.recv_timeout(LONG).unwrap();
        end.send(1).unwrap();
        assert_eq!(free(get(true, LONG)), Some(1));
        assert_eq!(free(get(false, SOON)), Some(1));
        assert!(starts.try_recv().is_err(), "2つ目を始めた");

        // もう渡したので、頼まれたら測り直す。
        assert_eq!(free(get(true, SOON)), None);
        starts.recv_timeout(LONG).unwrap().send(2).unwrap();
        assert_eq!(free(get(false, LONG)), Some(2));
    }

    #[test]
    fn a_failed_measurement_is_not_kept() {
        let measuring = Arc::<Measuring>::default();
        let failed = measuring.get(false, LONG, |_| panic!("途中で止まった"));
        assert!(failed.is_err());
        let next = measuring.get(false, LONG, |_| Ok(DiskReport::default()));
        assert!(matches!(next, Ok(Outcome::Measured(_))));
    }
}
