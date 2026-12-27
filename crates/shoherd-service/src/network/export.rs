//! 通信の一覧を、1往復を1行にしたテキストにする。古い順に並べる。

use std::fmt::Write as _;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use shoherd_core::{Action, Exchange, Measured, Millis, ModelCall, Session, mask};

use super::log::Span;

fn time(at: Millis) -> String {
    let at = Timestamp::from_millisecond(at).unwrap_or_default();
    let at = at.to_zoned_datetime(TimeZone::system());
    at.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

pub fn file_name(session: &Session, now: Millis) -> String {
    let now = Timestamp::from_millisecond(now).unwrap_or_default();
    let now = now.to_zoned_datetime(TimeZone::system());
    let project = session.project.chars();
    let project: String = project
        .map(|c| {
            if c.is_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    format!("network-{project}-{}.log", now.strftime("%Y%m%d-%H%M%S"))
}

/// `rows` は新しい順。
pub fn text(session: &Session, rows: &[Exchange], spans: &[Span], now: Millis) -> String {
    let title = session.title.as_deref().map(mask).unwrap_or_default();
    let mut text = format!(
        "# ShoHerd network log\n# session: {} {}\n# project: {}\n# exported: {}\n",
        session.id,
        one_line(&title),
        one_line(&session.project),
        time(now),
    );
    let first = rows.iter().map(|row| row.at).min().unwrap_or(now);
    for span in spans.iter().filter(|span| span.to >= first) {
        let _ = writeln!(text, "# measured: {} - {}", time(span.from), time(span.to));
    }
    for row in rows.iter().rev() {
        text.push_str(&line(row));
        text.push('\n');
    }
    text
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `名前=値` を並べた行。値がないものは `-` にする。
struct Line(String);

impl Line {
    fn put(&mut self, name: &str, value: Option<impl ToString>) {
        let value = value.map(|value| value.to_string());
        let value = value.filter(|value| !value.is_empty());
        let value = value.unwrap_or_else(|| "-".to_owned());
        let is_plain = |c: char| !c.is_whitespace() && !c.is_control() && !"\"=\\".contains(c);
        let value = if value.chars().all(is_plain) {
            value
        } else {
            serde_json::to_string(&value).unwrap_or_default()
        };
        let _ = write!(self.0, " {name}={value}");
    }
}

fn line(row: &Exchange) -> String {
    let mut line = Line(time(row.at));
    line.put("kind", Some(row.action.kind().key()));
    line.put("host", row.host.as_ref());
    let measured = row.measured.as_ref();
    line.put("sent", measured.map(|one| one.sent));
    line.put("received", measured.map(|one| one.received));
    let seconds = |length: Millis| format!("{:.1}s", length as f64 / 1000.0);
    line.put("duration", row.duration.map(seconds));
    let state = match (row.live, row.failed) {
        (true, _) => "running",
        (_, true) => "failed",
        _ => "done",
    };
    line.put("state", Some(state));
    put_action(&mut line, &row.action);
    if let Some(measured) = measured {
        put_measured(&mut line, measured);
    }
    line.0
}

fn put_action(line: &mut Line, action: &Action) {
    match action {
        Action::Model(call) => put_model(line, call),
        Action::Mcp { server, tool } => {
            line.put("server", Some(server));
            line.put("tool", Some(tool));
        }
        Action::Web {
            search,
            target,
            status,
        } => {
            line.put(if *search { "query" } else { "url" }, Some(target));
            if status.is_some() {
                line.put("status", *status);
            }
        }
        Action::Command { command } => line.put("command", Some(command)),
        Action::Other { process, telemetry } => {
            line.put("process", Some(process));
            if *telemetry {
                line.put("purpose", Some("telemetry"));
            }
        }
    }
}

fn put_model(line: &mut Line, call: &ModelCall) {
    line.put("model", call.model.as_ref());
    line.put("input_tokens", call.input);
    line.put("cached_tokens", call.cached);
    line.put("output_tokens", call.output);
    line.put("request_id", call.request_id.as_ref());
    if let Some(failure) = &call.failure {
        line.put("status", failure.status);
        line.put("error", failure.code.as_ref());
        line.put("attempt", failure.attempt);
    }
}

fn put_measured(line: &mut Line, measured: &Measured) {
    line.put("remote", Some(measured.remotes.join(",")));
    line.put("local", measured.local.as_ref());
    line.put("interface", Some(&measured.interface));
    line.put("protocol", Some(&measured.protocol));
    line.put("rtt", measured.rtt.map(|rtt| format!("{rtt:.1}ms")));
    line.put("resent", Some(measured.resent));
    let kin = measured.kin.iter();
    let kin: Vec<_> = kin
        .map(|kin| format!("{}({})", kin.name, kin.pid))
        .collect();
    line.put("processes", Some(kin.join("<-")));
    if measured.trips > 1 {
        line.put("trips", Some(measured.trips));
    }
    if measured.shared {
        line.put("shared", Some(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shoherd_core::{Failure, Kin};

    fn row(at: Millis, action: Action) -> Exchange {
        Exchange {
            id: String::new(),
            at,
            duration: Some(12_345),
            live: false,
            host: Some("api.example.com".into()),
            failed: action.has_failed(),
            action,
            measured: None,
        }
    }

    /// 時刻を除いた部分。
    fn body(row: &Exchange) -> String {
        let line = line(row);
        line.split_once(' ').unwrap().1.to_owned()
    }

    #[test]
    fn a_line_holds_everything_about_one_trip() {
        let failure = Failure {
            status: Some(529),
            ..Failure::default()
        };
        let mut row = row(
            0,
            Action::Model(ModelCall {
                model: Some("m1".into()),
                input: Some(9),
                failure: Some(failure),
                ..ModelCall::default()
            }),
        );
        let model = "model=m1 input_tokens=9 cached_tokens=- output_tokens=- request_id=- \
                     status=529 error=- attempt=-";
        assert_eq!(
            body(&row),
            format!(
                "kind=model host=api.example.com sent=- received=- duration=12.3s state=failed {model}"
            )
        );
        let kin = |pid, name: &str| Kin {
            pid,
            name: name.into(),
            started_at: None,
        };
        row.measured = Some(Measured {
            sent: 10,
            received: 20,
            rtt: Some(12.34),
            remotes: vec!["203.0.113.1:443".into()],
            interface: "en0".into(),
            protocol: "tcp4".into(),
            kin: vec![kin(2, "git"), kin(1, "claude")],
            ..Measured::default()
        });
        let measured = "remote=203.0.113.1:443 local=- interface=en0 protocol=tcp4 rtt=12.3ms \
                        resent=0 processes=git(2)<-claude(1)";
        assert!(body(&row).ends_with(measured), "{}", body(&row));
        assert!(body(&row).contains("sent=10 received=20"));
    }

    #[test]
    fn a_value_never_breaks_the_line() {
        let command = "echo \"a\"\nb".to_owned();
        let line = body(&row(0, Action::Command { command }));
        assert!(line.ends_with(r#"command="echo \"a\"\nb""#), "{line}");
    }
}
