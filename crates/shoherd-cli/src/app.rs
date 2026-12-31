//! どのコマンドも使う、読み取りの入口、ID の探し方、結果の出し方。

use std::collections::HashMap;
use std::error::Error;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use shoherd_adapters::{HarnessHomes, SystemProcesses};
use shoherd_core::{Millis, Session};
use shoherd_service::{Error as ServiceError, PublicApi, PublicPorts, SystemOpener, config_dir};

use crate::text::{Text, line};

/// 縮めた ID の、いちばん短い長さ。
const SHORTEST: usize = 8;
/// 当てはまるものが多いときに、並べる数。
const MAX_CANDIDATES: usize = 10;

pub struct App {
    pub api: PublicApi,
    pub text: Text,
    pub home: Option<PathBuf>,
    pub now: Millis,
}

/// 標準出力に出す結果と、標準エラーに出す案内。
pub struct Reply {
    pub body: String,
    pub note: Option<String>,
}

impl From<String> for Reply {
    fn from(body: String) -> Self {
        Self { body, note: None }
    }
}

pub type Outcome = Result<Reply, Failure>;

/// できなかった理由。`code` は、プログラムで見分けるための名前。
#[derive(Debug)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
    /// 当てはまったものの ID か場所
    pub candidates: Vec<String>,
}

impl Failure {
    pub fn new(code: &'static str, message: String) -> Self {
        Self {
            code,
            message,
            candidates: Vec::new(),
        }
    }

    fn json(&self) -> Value {
        let mut body = json!({"code": self.code, "message": self.message});
        if !self.candidates.is_empty() {
            body["candidates"] = json!(self.candidates);
        }
        json!({ "error": body })
    }

    pub fn text(&self) -> String {
        let candidates = self.candidates.iter().take(MAX_CANDIDATES);
        let mut text = self.message.clone();
        for one in candidates {
            let _ = write!(text, "\n  {}", line(one));
        }
        text
    }
}

impl App {
    pub fn new() -> Result<Self, Box<dyn Error>> {
        let home = std::env::home_dir();
        let now = || jiff::Timestamp::now().as_millisecond();
        let system_language = sys_locale::get_locale().unwrap_or_default();
        let ports = PublicPorts {
            opener: Box::new(SystemOpener),
            now: Box::new(now),
            home: home.clone(),
            system_language,
        };
        let api = PublicApi::new(
            HarnessHomes::from_env()?,
            &config_dir()?,
            Box::<SystemProcesses>::default(),
            ports,
        );
        let text = Text::new(&api.settings());
        let now = now();
        Ok(Self {
            api,
            text,
            home,
            now,
        })
    }

    /// CPU 使用率は前回との差で求めるため、少し間をあけて2回調べる。
    pub fn measure(&self) {
        self.api.refresh();
        thread::sleep(Duration::from_millis(500));
        self.api.refresh();
    }

    /// 縮めた ID から、一覧のセッションを1つ選ぶ。
    pub fn session(&self, given: &str) -> Result<Session, Failure> {
        let snapshot = self.api.snapshot();
        let ids = snapshot.sessions.iter().map(|session| session.id.as_str());
        let id = select(ids, given).map_err(|found| {
            let hours = self.api.settings().listed_hours.to_string();
            let values = [("id", given), ("hours", &hours)];
            self.unmatched(self.text.fill("cli.noSession", &values), given, &found)
        })?;
        self.api.session(id).map_err(|error| self.failure(&error))
    }

    /// 1つに決まらなかった理由。
    pub fn unmatched(&self, missing: String, given: &str, found: &[&str]) -> Failure {
        if found.is_empty() {
            return Failure::new("not-found", missing);
        }
        Failure {
            code: "ambiguous",
            message: self.text.fill("cli.ambiguous", &[("id", given)]),
            candidates: found.iter().map(|&id| id.to_owned()).collect(),
        }
    }

    pub fn failure(&self, error: &ServiceError) -> Failure {
        match error {
            ServiceError::NotFound => Failure::new("not-found", self.text.get("open.notFound")),
            ServiceError::NoEditor => Failure::new("no-editor", self.text.get("open.noEditor")),
            ServiceError::Failed(reason) => {
                let message = self.text.fill("detail.failed", &[("reason", reason)]);
                Failure::new("failed", message)
            }
            other => Failure::new("failed", format!("{other:?}")),
        }
    }

    /// 並べきれなかった件数の案内。
    pub fn rest(&self, count: usize) -> Option<String> {
        let values = [("count", &*count.to_string())];
        (count > 0).then(|| self.text.fill("cli.rest", &values))
    }

    /// ホームを `~` にした場所。
    pub fn path(&self, path: &Path) -> String {
        let home = self.home.as_deref();
        let short = home.and_then(|home| path.strip_prefix(home).ok());
        line(&match short {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
            Some(rest) => format!("~/{}", rest.display()),
            None => path.display().to_string(),
        })
    }

    /// 渡された場所の、絶対パス。`~` と、今いるフォルダからの場所も使える。
    pub fn absolute(&self, given: &str) -> PathBuf {
        let path = self.expanded(given);
        std::path::absolute(&path).unwrap_or(path)
    }

    fn expanded(&self, given: &str) -> PathBuf {
        match (given.strip_prefix('~'), &self.home) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(given),
        }
    }
}

/// 縮めた ID に当てはまるもの。1つに決まらなければ、当てはまったすべてを返す。
///
/// `<ツール>:<ID>` の全体でも、`:` から後ろだけでもよい。
pub fn select<'a>(
    ids: impl Iterator<Item = &'a str>,
    given: &str,
) -> Result<&'a str, Vec<&'a str>> {
    let ids: Vec<_> = ids.collect();
    let same = ids.iter().copied();
    let same: Vec<_> = same.filter(|id| *id == given || own(id) == given).collect();
    let found = if same.is_empty() && !given.is_empty() {
        let is_start = |id: &&str| id.starts_with(given) || own(id).starts_with(given);
        ids.into_iter().filter(is_start).collect()
    } else {
        same
    };
    match found[..] {
        [one] => Ok(one),
        _ => Err(found),
    }
}

/// ツールの名前を除いた ID。
fn own(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, own)| own)
}

/// ほかと重ならない長さまで縮めた ID。
pub fn short_ids<'a>(ids: impl Iterator<Item = &'a str>) -> HashMap<&'a str, &'a str> {
    let mut ids: Vec<_> = ids.map(|id| (own(id), id)).collect();
    ids.sort_unstable();
    let common = |a: &str, b: &str| {
        let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b);
        same.map(|(a, _)| a.len_utf8()).sum::<usize>()
    };
    let near = |at: Option<usize>, own: &str| {
        let other = at.and_then(|at| ids.get(at));
        other.map_or(0, |(other, _)| common(own, other))
    };
    let short = ids.iter().enumerate().map(|(at, (own, id))| {
        let shared = near(at.checked_sub(1), own).max(near(Some(at + 1), own));
        let ends = own.char_indices().map(|(at, one)| at + one.len_utf8());
        let mut ends = ends.filter(|end| *end > shared && *end >= SHORTEST);
        // 同じ ID が別のツールにもあれば、全体を書かないと選べない。
        let is_same = shared == own.len();
        let end = ends.next().unwrap_or(own.len());
        (*id, if is_same { *id } else { &own[..end] })
    });
    short.collect()
}

pub fn json(value: &impl Serialize) -> Result<Reply, Failure> {
    let body = serde_json::to_string_pretty(value);
    let body = body.map_err(|error| Failure::new("failed", error.to_string()))?;
    Ok((body + "\n").into())
}

/// 結果を出し、終了コードを決める。
pub fn finish(outcome: Outcome, as_json: bool) -> io::Result<ExitCode> {
    match outcome {
        Ok(Reply { body, note }) => {
            let mut out = io::stdout().lock();
            match out.write_all(body.as_bytes()).and_then(|()| out.flush()) {
                // `| head` などで読み手が閉じたら、静かに終わる。
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
                result => result?,
            }
            if let Some(note) = note.filter(|_| !as_json) {
                eprintln!("{note}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(failure) => {
            if as_json {
                eprintln!("{}", failure.json());
            } else {
                eprintln!("{}", failure.text());
            }
            Ok(ExitCode::FAILURE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: [&str; 4] = [
        "claude-code:0a1b2c3d-1",
        "claude-code:0a1b2c3d-2",
        "codex:ffff0000-1",
        "grok:ffff0000-1",
    ];

    #[test]
    fn an_id_can_be_shortened_until_it_is_shared() {
        let pick = |given| select(IDS.into_iter(), given);
        assert_eq!(pick("0a1b2c3d-1"), Ok(IDS[0]));
        assert_eq!(pick("claude-code:0a1b2c3d-2"), Ok(IDS[1]));
        assert_eq!(pick("codex:ff"), Ok(IDS[2]));
        assert_eq!(pick("0a1"), Err(vec![IDS[0], IDS[1]]));
        assert_eq!(pick("ffff0000-1"), Err(vec![IDS[2], IDS[3]]));
        assert_eq!(pick("b"), Err(Vec::new()));
        assert_eq!(pick(""), Err(Vec::new()));
        // 別の ID の始めと同じでも、ちょうど同じものがあればそれにする。
        assert_eq!(select(["a:12", "a:123"].into_iter(), "12"), Ok("a:12"));
    }

    #[test]
    fn a_shown_id_always_selects_its_session() {
        let ids = [
            "codex:0193abcd-ef01-1",
            "codex:0193abcd-ef02-1",
            "agy:short",
        ];
        let all: Vec<_> = IDS.into_iter().chain(ids).collect();
        let short = short_ids(all.iter().copied());
        assert_eq!(short[IDS[0]], "0a1b2c3d-1");
        assert_eq!(short[IDS[2]], IDS[2]);
        assert_eq!(short["codex:0193abcd-ef01-1"], "0193abcd-ef01");
        assert_eq!(short["agy:short"], "short");
        for id in &all {
            assert_eq!(select(all.iter().copied(), short[id]), Ok(*id));
        }
        assert_eq!(
            short_ids(["a:0123456789"].into_iter())["a:0123456789"],
            "01234567"
        );
    }
}
