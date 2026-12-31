//! 道具に渡す指定。知らない名前の指定は断る。無視すると、絞り込んだつもりで全部を読む。

use std::borrow::Cow;

use rmcp::schemars::{self, JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Deserialize;
use serde::de::{Deserializer, Error};
use shoherd_core::{ActionKind, DiskSource, Harness, MarkColor, Status};

use crate::args::Named;

/// 決まった名前の1つ。`shoherd` コマンドの引数と同じ名前を使う。
#[derive(Debug, Clone)]
pub struct Name<T>(pub T);

impl<'de, T: Named> Deserialize<'de> for Name<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let given = String::deserialize(from)?;
        T::find(&given).map(Self).ok_or_else(|| {
            let names = T::names().join(", ");
            D::Error::custom(format!("'{given}' is not one of {names}"))
        })
    }
}

impl<T: Named> JsonSchema for Name<T> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        std::any::type_name::<T>().into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "enum": T::names() })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct One {
    /// ID from list_sessions or list_conversations
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sessions {
    /// Only sessions in these states
    pub status: Option<Vec<Name<Status>>>,
    /// Only sessions of this agent
    pub tool: Option<Name<Harness>>,
    /// Only sessions whose folder contains this text
    pub project: Option<String>,
    /// Include finished sessions, and those the user stopped watching
    pub all: Option<bool>,
    /// Return at most this many (30 by default, 100 at most)
    pub limit: Option<usize>,
    /// Skip this many. Pass nextOffset from the previous result to continue
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Network {
    /// ID from list_sessions
    pub id: String,
    /// Only this kind of traffic
    pub kind: Option<Name<ActionKind>>,
    /// Return at most this many (30 by default, 100 at most)
    pub limit: Option<usize>,
    /// Skip this many. Pass nextOffset from the previous result to continue
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    /// ID from list_sessions
    pub id: String,
    /// Row from list_network
    pub row: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionFiles {
    /// ID from list_sessions
    pub id: String,
    /// Return at most this many (30 by default, 100 at most)
    pub limit: Option<usize>,
    /// Skip this many. Pass nextOffset from the previous result to continue
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conversations {
    /// Only conversations of this agent
    pub tool: Option<Name<Harness>>,
    /// Only conversations whose folder contains this text
    pub project: Option<String>,
    /// Only conversations written within this time, such as 30m, 24h or 7d
    pub since: Option<String>,
    /// Return at most this many (30 by default, 100 at most)
    pub limit: Option<usize>,
    /// Skip this many. Pass nextOffset from the previous result to continue
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Memories {
    /// Only memories of this agent
    pub tool: Option<Name<Harness>>,
    /// Only memories whose project folder contains this text
    pub project: Option<String>,
    /// Return at most this many (30 by default, 100 at most)
    pub limit: Option<usize>,
    /// Skip this many. Pass nextOffset from the previous result to continue
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    /// Only data of this tool
    pub tool: Option<Name<DiskSource>>,
    /// Measure again, instead of returning what was measured in the last 5 minutes
    pub remeasure: Option<bool>,
    /// Return at most this many (30 by default, 100 at most)
    pub limit: Option<usize>,
    /// Skip this many. Pass nextOffset from the previous result to continue
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Text {
    /// Path that another tool returned
    pub path: String,
    /// Line to start from (1 by default)
    pub line: Option<usize>,
    /// Character of that line to start from (1 by default). Needed only to continue a very long line
    pub column: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Color {
    /// ID from list_sessions
    pub id: String,
    pub color: Name<Option<MarkColor>>,
}
