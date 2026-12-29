//! 各ツールの CLI に、版、ログインしているか、使えるモデルを聞く。
//!
//! 会話は始めないので、利用枠は使わない。

use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use shoherd_core::Harness;

use crate::acp;
use crate::agent::{Effort, Tool};
use crate::command::{finish, prepare, run};

const LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inspection {
    pub version: Option<String>,
    /// 分からなければ `None`
    pub signed_in: Option<bool>,
    pub models: Vec<Model>,
}

/// 選べるモデル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    /// 番号の付いた名前
    pub name: String,
    /// 選べる深さ。浅い順
    pub efforts: Vec<Effort>,
    pub default_effort: Option<Effort>,
    /// 前の世代のモデルか
    pub older: bool,
    /// まだ選んでいないときに使うモデルか
    pub suggested: bool,
}

pub fn inspect(tool: &Tool, is_used: bool) -> Option<Inspection> {
    prepare(tool)?;
    let (version, (signed_in, models)) = thread::scope(|scope| {
        let version = scope.spawn(|| version(tool));
        let found = match tool.harness {
            _ if !is_used => (Some(false), Vec::new()),
            Harness::ClaudeCode => claude(tool),
            Harness::Codex => codex(tool),
            Harness::Agy => acp::inspect(tool, LIMIT),
            Harness::Grok => (grok(tool), Vec::new()),
            // 聞くと、会話を動かすサーバーが立ち上がって残る。ログインしているかは DB で調べる（`provider`）。
            Harness::OpenCode => (None, Vec::new()),
        };
        (version.join().ok().flatten(), found)
    });
    Some(Inspection {
        version,
        signed_in,
        models,
    })
}

fn version(tool: &Tool) -> Option<String> {
    // 版は、どの場所でも同じ。
    let mut command = prepare(&Tool {
        home: None,
        ..tool.clone()
    })?;
    command.arg("--version");
    let output = run(command, "", LIMIT).ok()?;
    version_in(&String::from_utf8_lossy(&output))
}

/// `codex-cli 0.180.0` や `opencode v2.6.7` などの、最初に出てくる番号。
fn version_in(text: &str) -> Option<String> {
    let is_version =
        |word: &&str| word.contains('.') && word.starts_with(|first: char| first.is_ascii_digit());
    let mut words = text
        .split_whitespace()
        .map(|word| word.strip_prefix('v').unwrap_or(word));
    words.find(is_version).map(str::to_owned)
}

fn claude(tool: &Tool) -> (Option<bool>, Vec<Model>) {
    thread::scope(|scope| {
        let signed_in = scope.spawn(|| {
            let mut command = prepare(tool)?;
            command.args(["auth", "status"]);
            // ログインしていなければ、失敗で終わる。
            let (_, output) = finish(command, "", LIMIT).ok()?;
            let status: Value = serde_json::from_slice(&output).ok()?;
            status["loggedIn"].as_bool()
        });
        let models = claude_models(tool).unwrap_or_default();
        (signed_in.join().ok().flatten(), models)
    })
}

fn claude_models(tool: &Tool) -> Option<Vec<Model>> {
    const ASK: &str =
        r#"{"type":"control_request","request_id":"1","request":{"subtype":"initialize"}}"#;
    let mut command = prepare(tool)?;
    command
        .current_dir(std::env::temp_dir())
        .args(["--print", "--verbose"])
        .args(["--input-format", "stream-json"])
        .args(["--output-format", "stream-json"])
        .args(["--setting-sources", "", "--strict-mcp-config"])
        .args(["--tools", "", "--no-session-persistence"]);
    let output = run(command, &format!("{ASK}\n"), LIMIT).ok()?;
    let mut lines = output.split(|byte| *byte == b'\n');
    lines.find_map(|line| {
        let line: Value = serde_json::from_slice(line).ok()?;
        let models = line["response"]["response"]["models"].as_array()?;
        Some(read_claude_models(models))
    })
}

fn read_claude_models(models: &[Value]) -> Vec<Model> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct One {
        value: String,
        resolved_model: Option<String>,
        display_name: String,
        #[serde(default)]
        supported_effort_levels: Vec<Value>,
        #[serde(default)]
        overflow: bool,
    }
    let mut seen = HashSet::new();
    let models = models.iter().filter_map(|model| {
        let one: One = serde_json::from_value(model.clone()).ok()?;
        // 「標準」は、ほかのどれかと同じモデルを指す。
        let is_duplicate = one.value == "default";
        // 略称のままだと、新しいモデルが出たときに中身が変わる。
        let id = one.resolved_model.unwrap_or(one.value);
        if is_duplicate || !seen.insert(id.clone()) {
            return None;
        }
        let efforts = known_efforts(&one.supported_effort_levels);
        Some(Model {
            name: with_version(&one.display_name, &id),
            id,
            // 短い設計図を返すだけなので、浅くても十分にできる。
            default_effort: efforts.first().copied(),
            efforts,
            older: one.overflow,
            suggested: false,
        })
    });
    let mut models: Vec<_> = models.collect();
    models.sort_by_key(|model| model.older);
    let usual = models.iter().position(|model| model.id.contains("sonnet"));
    if let Some(model) = models.get_mut(usual.unwrap_or(0)) {
        model.suggested = true;
    }
    models
}

fn codex(tool: &Tool) -> (Option<bool>, Vec<Model>) {
    thread::scope(|scope| {
        let signed_in = scope.spawn(|| {
            let mut command = prepare(tool)?;
            command.args(["login", "status"]);
            finish(command, "", LIMIT).ok().map(|(success, _)| success)
        });
        let models = || {
            let mut command = prepare(tool)?;
            command.args(["debug", "models"]);
            let output = run(command, "", LIMIT).ok()?;
            let found: Value = serde_json::from_slice(&output).ok()?;
            Some(read_codex_models(found["models"].as_array()?))
        };
        let models = models().unwrap_or_default();
        (signed_in.join().ok().flatten(), models)
    })
}

fn read_codex_models(models: &[Value]) -> Vec<Model> {
    #[derive(Deserialize)]
    struct One {
        slug: String,
        display_name: String,
        visibility: Option<String>,
        default_reasoning_level: Option<Value>,
        #[serde(default)]
        supported_reasoning_levels: Vec<Level>,
    }
    #[derive(Deserialize)]
    struct Level {
        effort: Value,
    }
    let models = models.iter().filter_map(|model| {
        let one: One = serde_json::from_value(model.clone()).ok()?;
        if one
            .visibility
            .is_some_and(|visibility| visibility != "list")
        {
            return None;
        }
        let levels = one.supported_reasoning_levels.into_iter();
        let efforts = known_efforts(&levels.map(|level| level.effort).collect::<Vec<_>>());
        let default = one.default_reasoning_level.and_then(|level| effort(&level));
        Some(Model {
            name: with_version(&one.display_name, &one.slug),
            id: one.slug,
            default_effort: default
                .filter(|default| efforts.contains(default))
                .or(efforts.first().copied()),
            efforts,
            older: false,
            suggested: false,
        })
    });
    let mut models: Vec<_> = models.collect();
    if let Some(first) = models.first_mut() {
        first.suggested = true;
    }
    models
}

/// 監視だけをするので、モデルは調べない。
fn grok(tool: &Tool) -> Option<bool> {
    let mut command = prepare(tool)?;
    command.arg("models");
    let (success, output) = finish(command, "", LIMIT).ok()?;
    let output = String::from_utf8_lossy(&output);
    Some(success && !output.contains("not authenticated"))
}

fn effort(value: &Value) -> Option<Effort> {
    Effort::deserialize(value).ok()
}

/// 知っている深さだけを、浅い順に並べる。ほかの作業を始めるものなどは出さない。
pub fn known_efforts(values: &[Value]) -> Vec<Effort> {
    let mut efforts: Vec<_> = values.iter().filter_map(effort).collect();
    efforts.sort_unstable();
    efforts.dedup();
    efforts
}

/// 番号のない名前は、ID から番号の付いた名前を作る。ID にもなければ、そのまま返す。
pub fn with_version(name: &str, id: &str) -> String {
    // 6桁以上の数字は日付。
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let parts = id
        .split('-')
        .filter(|part| part.len() < 6 || !is_number(part));
    let parts: Vec<_> = parts.collect();
    if name.contains(|one: char| one.is_ascii_digit()) || !parts.iter().any(|part| is_number(part))
    {
        return name.to_owned();
    }
    let mut made = String::new();
    let mut after_number = false;
    for part in parts {
        let number = is_number(part);
        if !made.is_empty() {
            made.push(if number && after_number { '.' } else { ' ' });
        }
        let mut letters = part.chars();
        made.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        made.push_str(letters.as_str());
        after_number = number;
    }
    made
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn versions_are_found_in_the_output() {
        for (text, version) in [
            ("2.1.358 (Claude Code)\n", Some("2.1.358")),
            ("codex-cli 0.180.0\n", Some("0.180.0")),
            ("grok 0.2.3 (14d81fd875e) [stable]\n", Some("0.2.3")),
            ("opencode v2.6.7\n", Some("2.6.7")),
            ("unknown\n", None),
        ] {
            assert_eq!(version_in(text).as_deref(), version, "{text}");
        }
    }

    #[test]
    fn model_names_always_show_a_version_when_there_is_one() {
        for (name, id, shown) in [
            ("Opus 5.6", "claude-opus-5-6", "Opus 5.6"),
            ("Opus", "claude-opus-5-6", "Claude Opus 5.6"),
            ("Haiku", "claude-haiku-4-5-20251001", "Claude Haiku 4.5"),
            ("Gemini Hydrogen", "gemini-4-hydrogen", "Gemini 4 Hydrogen"),
            ("Gemini Helium", "gemini-helium", "Gemini Helium"),
            ("GPT-6.3-Astra", "gpt-6.3-astra", "GPT-6.3-Astra"),
        ] {
            assert_eq!(with_version(name, id), shown);
        }
    }

    #[test]
    fn claude_models_are_pinned_and_older_ones_come_last() {
        let models = [
            json!({"value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default"}),
            json!({"value": "old", "resolvedModel": "claude-sonnet-5-5", "displayName": "Sonnet 5.5",
                "supportedEffortLevels": ["low"], "overflow": true}),
            json!({"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus 5.6",
                "supportedEffortLevels": ["high", "low", "ultra"]}),
            json!({"value": "sonnet", "resolvedModel": "claude-sonnet-5-6", "displayName": "Sonnet 5.6",
                "supportedEffortLevels": ["low", "max"]}),
            json!({"value": "haiku", "resolvedModel": "claude-haiku-4-5", "displayName": "Haiku 4.5"}),
            json!({"unexpected": true}),
        ];
        let models = read_claude_models(&models);
        let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "claude-opus-5-6",
                "claude-sonnet-5-6",
                "claude-haiku-4-5",
                "claude-sonnet-5-5"
            ]
        );
        assert_eq!(models[0].efforts, [Effort::Low, Effort::High]);
        assert_eq!(models[2].default_effort, None);
        let suggested: Vec<_> = models.iter().map(|model| model.suggested).collect();
        assert_eq!(suggested, [false, true, false, false]);
    }

    #[test]
    fn hidden_codex_models_and_long_running_efforts_are_not_offered() {
        let model = |slug: &str, visibility: &str| {
            json!({"slug": slug, "display_name": slug, "visibility": visibility,
            "default_reasoning_level": "medium",
            "supported_reasoning_levels": [
                {"effort": "low"}, {"effort": "medium"}, {"effort": "ultra"}, {"effort": "persistent"}
            ]})
        };
        let models = read_codex_models(&[
            model("review", "hide"),
            model("gpt-6.3-astra", "list"),
            model("gpt-6-luna", "list"),
        ]);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gpt-6.3-astra");
        assert!(models[0].suggested && !models[1].suggested);
        assert_eq!(models[0].efforts, [Effort::Low, Effort::Medium]);
        assert_eq!(models[0].default_effort, Some(Effort::Medium));
    }
}
