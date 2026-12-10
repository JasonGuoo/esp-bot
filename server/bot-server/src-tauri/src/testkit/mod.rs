//! Offline test kit: deterministic stand-ins for every model touchpoint.
//!
//! Only the upstream model processes are replaced. The production Brain,
//! fast core, OpenCode harness client, Codex RPC client, worker transport and
//! gateway run unchanged against these fakes:
//!
//! * [`openai::FakeChat`]: OpenAI-compatible `/chat/completions` SSE server
//!   (fast-path HTTP routes, route racing, failures, the 〔转交〕 handoff).
//! * [`opencode::FakeOpenCode`]: the OpenCode V2 HTTP/SSE subset the harness uses.
//! * [`codex::connector`]: an in-process `codex app-server` JSON-RPC peer (Luna).
//! * `tests/fakes/local-models/{worker,memory_extract}.py`: ASR, TTS and
//!   memory-extraction subprocesses speaking the real JSONL contract.
//!
//! Every fake is scripted by a versioned fixture in `tests/fixtures/llm/`
//! (format `xiaodai-llm-fixture/1`, documented in `tests/fixtures/llm/README.md`).
#![allow(dead_code)]
pub mod codex;
pub mod openai;
pub mod opencode;

use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FORMAT: &str = "xiaodai-llm-fixture/1";
pub const PROVIDERS: &[&str] = &["openai-chat", "opencode", "codex-app-server", "local-models"];

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub format: String,
    pub id: String,
    pub provider: String,
    pub description: String,
    /// Provenance of a recorded fixture (tools/regression/record_llm_fixture.py).
    #[serde(default)]
    pub recorded: Option<Value>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub default: Option<Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub when: When,
    /// Use this rule at most this many times (then the next match applies).
    #[serde(default)]
    pub times: Option<usize>,
    pub response: Value,
}

/// All present conditions must hold. An empty `When` always matches.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    /// The last user text contains any of these.
    #[serde(default)]
    pub last_user_contains: Vec<String>,
    /// The whole prompt (system + context + messages) contains every one of these.
    #[serde(default)]
    pub prompt_contains: Vec<String>,
    /// 0-based index of the request seen by this fake instance.
    #[serde(default)]
    pub request_index: Option<usize>,
    /// The route id a FakeChat instance was started for.
    #[serde(default)]
    pub route: Option<String>,
    /// local-models only (matched by the Python fakes).
    #[serde(default)]
    pub audio_tag: Option<String>,
    #[serde(default)]
    pub transcript_contains: Vec<String>,
}

/// What a fake saw, used for matching.
pub struct Seen<'a> {
    pub last_user: &'a str,
    pub prompt: &'a str,
    pub index: usize,
    pub route: &'a str,
}

impl When {
    fn holds(&self, seen: &Seen<'_>) -> bool {
        (self.last_user_contains.is_empty() || self.last_user_contains.iter().any(|s| seen.last_user.contains(s.as_str())))
            && self.prompt_contains.iter().all(|s| seen.prompt.contains(s.as_str()))
            && self.request_index.is_none_or(|i| i == seen.index)
            && self.route.as_deref().is_none_or(|r| r == seen.route)
    }
}

pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/llm")
}
pub fn fakes_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fakes")
}

impl Fixture {
    pub fn load(name: &str) -> Self {
        let path = fixtures_dir().join(format!("{name}.json"));
        let fixture = Self::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        fixture
    }
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let fixture: Fixture = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        fixture.validate()?;
        Ok(fixture)
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT { return Err(format!("format must be {FORMAT}")); }
        if !PROVIDERS.contains(&self.provider.as_str()) { return Err(format!("unknown provider {}", self.provider)); }
        if self.id.is_empty() || self.description.trim().is_empty() { return Err("id and description are required".into()); }
        let responses = self.rules.iter().map(|r| &r.response).chain(self.default.iter());
        for response in responses {
            let ok = match self.provider.as_str() {
                "openai-chat" => serde_json::from_value::<openai::ChatResponse>(response.clone()).map(|_| ()),
                "opencode" => serde_json::from_value::<opencode::OpenCodeResponse>(response.clone()).map(|_| ()),
                "codex-app-server" => serde_json::from_value::<codex::CodexResponse>(response.clone()).map(|_| ()),
                _ => serde_json::from_value::<LocalResponse>(response.clone()).map(|_| ()),
            };
            ok.map_err(|e| format!("invalid {} response {response}: {e}", self.provider))?;
        }
        Ok(())
    }
}

/// Response shapes the Python local-model fakes accept (validated here too).
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LocalResponse {
    Transcript { text: String },
    Error { code: String, #[serde(default)] message: String },
    Extraction { value: Value },
}

/// Rule selection shared by the Rust fakes. Records which rule answered.
pub struct Script {
    fixture: Fixture,
    used: Mutex<Vec<usize>>,
    pub log: Mutex<Vec<String>>,
}

impl Script {
    pub fn new(fixture: Fixture) -> Self {
        let n = fixture.rules.len();
        Self { fixture, used: Mutex::new(vec![0; n]), log: Mutex::new(Vec::new()) }
    }
    pub fn pick<T: serde::de::DeserializeOwned>(&self, seen: &Seen<'_>) -> Option<T> {
        let mut used = self.used.lock().unwrap();
        for (i, rule) in self.fixture.rules.iter().enumerate() {
            if rule.times.is_some_and(|t| used[i] >= t) || !rule.when.holds(seen) { continue; }
            used[i] += 1;
            self.log.lock().unwrap().push(if rule.name.is_empty() { format!("rule-{i}") } else { rule.name.clone() });
            return Some(serde_json::from_value(rule.response.clone()).expect("validated fixture"));
        }
        let default = self.fixture.default.clone()?;
        self.log.lock().unwrap().push("default".into());
        Some(serde_json::from_value(default).expect("validated fixture"))
    }
    pub fn answered_by(&self) -> Vec<String> { self.log.lock().unwrap().clone() }
}

/// Private scratch root under `~/Xiaodai_Server/runtime/tmp/` (the only place tests write).
pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new(label: &str) -> Self {
        let home = std::env::var("HOME").expect("HOME");
        let dir = Path::new(&home).join("Xiaodai_Server/runtime/tmp/offline-e2e").join(format!("{label}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_committed_fixture_is_valid_and_ids_are_unique() {
        let mut ids = std::collections::HashSet::new();
        let mut count = 0;
        for entry in std::fs::read_dir(fixtures_dir()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") { continue; }
            let fixture = Fixture::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(ids.insert(fixture.id.clone()), "duplicate fixture id {}", fixture.id);
            count += 1;
        }
        assert!(count >= 5, "fixture directory looks empty");
    }

    #[test]
    fn rules_match_in_order_respect_times_and_fall_back_to_default() {
        let fixture: Fixture = serde_json::from_value(serde_json::json!({
            "format": FORMAT, "id": "t", "provider": "openai-chat", "description": "unit",
            "rules": [
                {"name": "once", "times": 1, "when": {"last_user_contains": ["a"]}, "response": {"kind": "handoff"}},
                {"name": "route", "when": {"route": "r2"}, "response": {"kind": "hang"}}
            ],
            "default": {"kind": "stream", "chunks": ["x"]}
        })).unwrap();
        fixture.validate().unwrap();
        let script = Script::new(fixture);
        let seen = |user, route| Seen { last_user: user, prompt: "", index: 0, route };
        assert!(matches!(script.pick::<openai::ChatResponse>(&seen("a", "r1")), Some(openai::ChatResponse::Handoff { .. })));
        assert!(matches!(script.pick::<openai::ChatResponse>(&seen("a", "r1")), Some(openai::ChatResponse::Stream { .. })));
        assert!(matches!(script.pick::<openai::ChatResponse>(&seen("b", "r2")), Some(openai::ChatResponse::Hang)));
        assert_eq!(script.answered_by(), ["once", "default", "route"]);
    }

    #[test]
    fn invalid_fixtures_are_rejected() {
        let bad = |v: Value| serde_json::from_value::<Fixture>(v).map_err(|e| e.to_string()).and_then(|f| f.validate());
        assert!(bad(serde_json::json!({"format":"other/1","id":"x","provider":"openai-chat","description":"d"})).is_err());
        assert!(bad(serde_json::json!({"format":FORMAT,"id":"x","provider":"nope","description":"d"})).is_err());
        assert!(bad(serde_json::json!({"format":FORMAT,"id":"x","provider":"openai-chat","description":"d",
            "default":{"kind":"stream","chunk":["typo"]}})).is_err());
        assert!(bad(serde_json::json!({"format":FORMAT,"id":"x","provider":"openai-chat","description":"d","surprise":1})).is_err());
    }
}
