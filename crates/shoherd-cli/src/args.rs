//! 引数の読み方。

use clap::builder::{PossibleValuesParser, TypedValueParser};
use shoherd_core::{ActionKind, DiskSource, Harness, MarkColor, Millis, PartKind, Status};
use shoherd_service::OpenWith;

/// 名前の1つを選ばせ、値にする。
fn one_of<T: Clone + Send + Sync + 'static, const N: usize>(
    choices: [(&'static str, T); N],
) -> impl TypedValueParser<Value = T> {
    let names = PossibleValuesParser::new(choices.each_ref().map(|(name, _)| *name));
    names.try_map(move |given| {
        let mut choices = choices.iter();
        let found = choices.find(|(name, _)| *name == given);
        found.map(|(_, value)| value.clone()).ok_or("unknown name")
    })
}

pub fn tool() -> impl TypedValueParser<Value = Harness> {
    let tools = [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::Agy,
        Harness::Grok,
        Harness::OpenCode,
    ];
    one_of(tools.map(|tool| (tool.key(), tool)))
}

pub fn source() -> impl TypedValueParser<Value = DiskSource> {
    one_of(DiskSource::ALL.map(|source| (source.key(), source)))
}

pub fn status() -> impl TypedValueParser<Value = Status> {
    one_of([
        ("running", Status::Running),
        ("compacting", Status::Compacting),
        ("waiting", Status::Waiting),
        ("stalled", Status::Stalled),
        ("limited", Status::Limited),
        ("orphan", Status::Orphan),
        ("interrupted", Status::Interrupted),
        ("stopped", Status::Stopped),
        ("completed", Status::Completed),
    ])
}

pub fn color() -> impl TypedValueParser<Value = Option<MarkColor>> {
    one_of([
        ("red", Some(MarkColor::Red)),
        ("orange", Some(MarkColor::Orange)),
        ("yellow", Some(MarkColor::Yellow)),
        ("green", Some(MarkColor::Green)),
        ("blue", Some(MarkColor::Blue)),
        ("purple", Some(MarkColor::Purple)),
        ("gray", Some(MarkColor::Gray)),
        ("none", None),
    ])
}

pub fn traffic() -> impl TypedValueParser<Value = ActionKind> {
    let kinds = [
        ActionKind::Model,
        ActionKind::Mcp,
        ActionKind::Web,
        ActionKind::Command,
        ActionKind::Other,
    ];
    one_of(kinds.map(|kind| (kind.key(), kind)))
}

pub fn part() -> impl TypedValueParser<Value = PartKind> {
    let parts = [
        PartKind::Tools,
        PartKind::System,
        PartKind::Instructions,
        PartKind::Summary,
        PartKind::Skills,
        PartKind::Messages,
        PartKind::Remarks,
        PartKind::Results,
        PartKind::Added,
        PartKind::PastSummaries,
    ];
    one_of(parts.map(|part| (part.key(), part)))
}

pub fn place() -> impl TypedValueParser<Value = OpenWith> {
    one_of([
        ("files", OpenWith::Files),
        ("terminal", OpenWith::Terminal),
        ("editor", OpenWith::Editor),
    ])
}

/// `30m`、`24h`、`7d`、`2w`
pub fn span(given: &str) -> Result<Millis, String> {
    let error = || format!("'{given}' is not a length of time such as 30m, 24h, 7d or 2w");
    let unit = given.chars().last().ok_or_else(error)?;
    let minutes: Millis = match unit {
        'm' => 1,
        'h' => 60,
        'd' => 24 * 60,
        'w' => 7 * 24 * 60,
        _ => return Err(error()),
    };
    let count: u32 = given[..given.len() - 1].parse().map_err(|_| error())?;
    Ok(Millis::from(count) * minutes * 60_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_of_time_has_a_unit() {
        assert_eq!(span("30m"), Ok(30 * 60_000));
        assert_eq!(span("7d"), Ok(7 * 24 * 60 * 60_000));
        assert_eq!(span("2w"), span("14d"));
        for wrong in ["", "7", "d", "-1d", "1.5h", "7日", "日"] {
            assert!(span(wrong).is_err(), "{wrong}");
        }
    }
}
