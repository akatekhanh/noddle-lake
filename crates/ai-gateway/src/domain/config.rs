//! A serving endpoint's configuration as the control plane sends it (the
//! openapi ServingEndpointConfig; the metastore validated it).

use serde::{Deserialize, Serialize};

/// What an external model is called for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    #[default]
    Chat,
    Completions,
    Embeddings,
}

impl Task {
    /// The provider path of the task (OpenAI-compatible).
    pub fn path(self) -> &'static str {
        match self {
            Task::Chat => "chat/completions",
            Task::Completions => "completions",
            Task::Embeddings => "embeddings",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalModel {
    #[serde(default)]
    pub connection: Option<String>,
    pub provider_model: String,
    #[serde(default)]
    pub task: Task,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServedEntity {
    pub name: String,
    #[serde(default)]
    pub entity_name: Option<String>,
    #[serde(default)]
    pub external_model: Option<ExternalModel>,
    /// Phase 17: the agent version this entity serves, filled in from the
    /// endpoint session's agents (the AI gateway runs it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::domain::agents::AgentSpec>,
    /// Phase 17 (P17c): `feature_spec` when `entity_name` is a feature spec
    /// (application::features answers it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_type: Option<String>,
}

impl ServedEntity {
    /// Whether the entity serves a feature spec (phase 17, P17c).
    pub fn is_feature_spec(&self) -> bool {
        self.entity_type.as_deref() == Some("feature_spec")
    }

    /// The connection an external model is called through.
    pub fn connection(&self) -> Option<&str> {
        let m = self.external_model.as_ref()?;
        m.connection
            .as_deref()
            .or(self.entity_name.as_deref())
            .filter(|c| !c.trim().is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficRoute {
    pub served_entity: String,
    pub percentage: u8,
}

/// What a limit counts against (openapi ServingRateLimit.key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitKey {
    /// One bucket for every caller.
    Endpoint,
    /// One bucket per caller.
    Principal,
    /// The named user's own bucket (replaces its per-caller bucket).
    User,
    /// One bucket shared by the named group's members.
    Group,
    /// The named service principal's own bucket (replaces its per-caller bucket).
    ServicePrincipal,
}

/// Calls and/or tokens per minute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLimit {
    pub key: LimitKey,
    /// The user, group or service principal a named key limits.
    #[serde(default)]
    pub principal: Option<String>,
    #[serde(default)]
    pub calls: Option<u32>,
    #[serde(default)]
    pub tokens: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PiiMode {
    #[default]
    None,
    Block,
    Mask,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guardrails {
    #[serde(default)]
    pub blocked_keywords: Vec<String>,
    #[serde(default)]
    pub pii: PiiMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServingConfig {
    pub served_entities: Vec<ServedEntity>,
    #[serde(default)]
    pub traffic: Vec<TrafficRoute>,
    #[serde(default)]
    pub rate_limits: Vec<RateLimit>,
    #[serde(default = "yes")]
    pub usage_tracking: bool,
    #[serde(default)]
    pub payload_logging: bool,
    #[serde(default)]
    pub guardrails: Option<Guardrails>,
    /// Served entities tried in order when the picked one answers 429 or
    /// 5xx or cannot be reached (phase 13).
    #[serde(default)]
    pub fallback: Vec<String>,
}

fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_metastore_shape() {
        let c: ServingConfig = serde_json::from_value(serde_json::json!({
            "served_entities": [{"name": "a", "entity_name": "openai",
                "external_model": {"provider_model": "m", "task": "embeddings"},
                "scale_to_zero": false}],
            "traffic": [{"served_entity": "a", "percentage": 100}],
            "rate_limits": [{"key": "principal", "calls": 2, "renewal_period": "minute"},
                {"key": "group", "principal": "analysts", "tokens": 9}],
            "fallback": ["a"],
            "inference_table": {"enabled": true, "catalog": "c", "schema": "s", "table_prefix": "p"},
            "guardrails": {"blocked_keywords": ["x"], "pii": "mask"}
        }))
        .unwrap();
        assert!(c.usage_tracking && !c.payload_logging);
        assert_eq!(c.served_entities[0].connection(), Some("openai"));
        assert_eq!(
            c.served_entities[0]
                .external_model
                .as_ref()
                .unwrap()
                .task
                .path(),
            "embeddings"
        );
        assert_eq!(c.rate_limits[0].key, LimitKey::Principal);
        assert_eq!(c.rate_limits[1].principal.as_deref(), Some("analysts"));
        assert_eq!(c.fallback, vec!["a".to_string()]);
    }
}
