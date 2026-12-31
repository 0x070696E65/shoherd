//! 引数の読み方。

use clap::builder::{PossibleValuesParser, TypedValueParser};
use shoherd_core::{ActionKind, DiskSource, Harness, MarkColor, Millis, PartKind, Status};
use shoherd_service::OpenWith;

/// 名前で選ぶもの。コマンドの引数と MCP の道具で、同じ名前を使う。
pub trait Named: Clone + Send + Sync + 'static {
    fn choices() -> Vec<(&'static str, Self)>;

    fn find(given: &str) -> Option<Self> {
        let mut choices = Self::choices().into_iter();
        choices
            .find(|(name, _)| *name == given)
            .map(|(_, value)| value)
    }

    fn names() -> Vec<&'static str> {
        let choices = Self::choices().into_iter();
        choices.map(|(name, _)| name).collect()
    }
}

/// 名前の1つを選ばせ、値にする。
pub fn one_of<T: Named>() -> impl TypedValueParser<Value = T> {
    let names = PossibleValuesParser::new(T::names());
    names.try_map(|given| T::find(&given).ok_or("unknown name"))
}

impl Named for Harness {
    fn choices() -> Vec<(&'static str, Self)> {
        let tools = [
            Self::ClaudeCode,
            Self::Codex,
            Self::Agy,
            Self::Grok,
            Self::OpenCode,
        ];
        tools.map(|tool| (tool.key(), tool)).into()
    }
}

impl Named for DiskSource {
    fn choices() -> Vec<(&'static str, Self)> {
        Self::ALL.map(|source| (source.key(), source)).into()
    }
}

impl Named for Status {
    fn choices() -> Vec<(&'static str, Self)> {
        vec![
            ("running", Self::Running),
            ("compacting", Self::Compacting),
            ("waiting", Self::Waiting),
            ("stalled", Self::Stalled),
            ("limited", Self::Limited),
            ("orphan", Self::Orphan),
            ("interrupted", Self::Interrupted),
            ("stopped", Self::Stopped),
            ("completed", Self::Completed),
        ]
    }
}

/// `none` で外す。
impl Named for Option<MarkColor> {
    fn choices() -> Vec<(&'static str, Self)> {
        vec![
            ("red", Some(MarkColor::Red)),
            ("orange", Some(MarkColor::Orange)),
            ("yellow", Some(MarkColor::Yellow)),
            ("green", Some(MarkColor::Green)),
            ("blue", Some(MarkColor::Blue)),
            ("purple", Some(MarkColor::Purple)),
            ("gray", Some(MarkColor::Gray)),
            ("none", None),
        ]
    }
}

impl Named for ActionKind {
    fn choices() -> Vec<(&'static str, Self)> {
        let kinds = [
            Self::Model,
            Self::Mcp,
            Self::Web,
            Self::Command,
            Self::Other,
        ];
        kinds.map(|kind| (kind.key(), kind)).into()
    }
}

impl Named for PartKind {
    fn choices() -> Vec<(&'static str, Self)> {
        let parts = [
            Self::Tools,
            Self::System,
            Self::Instructions,
            Self::Summary,
            Self::Skills,
            Self::Messages,
            Self::Remarks,
            Self::Results,
            Self::Added,
            Self::PastSummaries,
        ];
        parts.map(|part| (part.key(), part)).into()
    }
}

impl Named for OpenWith {
    fn choices() -> Vec<(&'static str, Self)> {
        vec![
            ("files", Self::Files),
            ("terminal", Self::Terminal),
            ("editor", Self::Editor),
        ]
    }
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
