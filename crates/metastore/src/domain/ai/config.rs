//! A serving endpoint's configuration (openapi ServingEndpointConfig,
//! business-spec ai.serving_endpoints and ai.ai_gateway): served entities,
//! the traffic split, rate limits, usage tracking, payload logging and
//! guardrails. Parsed from the request and validated as a whole, so a stored
//! configuration is always one the AI gateway can route.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use lake_kernel::domain::DomainError;

pub use super::gateway::InferenceTableConfig;
use super::gateway::{check_fallback, check_limits};

/// Most served entities one endpoint may have.
pub const MAX_ENTITIES: usize = 10;
/// Most blocked keywords one endpoint may have.
pub const MAX_KEYWORDS: usize = 100;
const MAX_KEYWORD_LEN: usize = 100;
const MAX_NAME_LEN: usize = 63;
const MAX_MODEL_LEN: usize = 255;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// What an external model is called for (openapi ServedEntity.external_model.task).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    Chat,
    Completions,
    Embeddings,
}

/// A model behind an OPENAI_COMPATIBLE connection (bring your own key).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalModel {
    /// The connection's name; `entity_name` may carry it instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    pub provider_model: String,
    #[serde(default = "default_task")]
    pub task: Task,
}

fn default_task() -> Task {
    Task::Chat
}

/// One served entity (openapi ServedEntity).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServedEntity {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_model: Option<ExternalModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute_size: Option<String>,
    #[serde(default)]
    pub scale_to_zero: bool,
    /// Phase 17 (P17c): `feature_spec` when `entity_name` names a feature
    /// spec; absent for a model version or an external model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_type: Option<EntityType>,
}

/// openapi ServedEntity.entity_type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityType {
    FeatureSpec,
}

/// What a served entity resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityTarget<'a> {
    /// An external model through the named connection.
    External { connection: &'a str },
    /// A version of a catalog registered model (`catalog.schema.model`).
    ModelVersion { model: &'a str },
    /// A feature spec (`catalog.schema.spec`), phase 17 (P17c).
    FeatureSpec { spec: &'a str },
}

impl ServedEntity {
    /// The connection or the registered model this entity serves.
    pub fn target(&self) -> Result<EntityTarget<'_>, DomainError> {
        if self.entity_type == Some(EntityType::FeatureSpec) {
            return self.feature_spec_target();
        }
        match &self.external_model {
            Some(m) => {
                let connection = m
                    .connection
                    .as_deref()
                    .or(self.entity_name.as_deref())
                    .filter(|c| !c.trim().is_empty())
                    .ok_or_else(|| {
                        invalid(format!(
                            "served entity {} names no connection for its external model",
                            self.name
                        ))
                    })?;
                Ok(EntityTarget::External { connection })
            }
            None => {
                let model = self
                    .entity_name
                    .as_deref()
                    .filter(|m| m.split('.').count() == 3)
                    .ok_or_else(|| {
                        invalid(format!(
                            "served entity {} needs entity_name catalog.schema.model or an external_model",
                            self.name
                        ))
                    })?;
                Ok(EntityTarget::ModelVersion { model })
            }
        }
    }
}

/// One route of the traffic split.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrafficRoute {
    pub served_entity: String,
    pub percentage: u8,
}

/// What a rate limit counts against (phase 13 adds the named keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitKey {
    /// One bucket for every caller.
    Endpoint,
    /// One bucket per caller.
    Principal,
    /// The named user's own bucket.
    User,
    /// One bucket shared by the named group's members.
    Group,
    /// The named service principal's own bucket.
    ServicePrincipal,
}

impl LimitKey {
    /// Whether the limit names a user, group or service principal.
    pub fn is_named(self) -> bool {
        matches!(
            self,
            LimitKey::User | LimitKey::Group | LimitKey::ServicePrincipal
        )
    }
}

/// Requests and/or tokens per renewal period (only `minute` exists).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLimit {
    pub key: LimitKey,
    /// The user, group or service principal a named key limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calls: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u32>,
    #[serde(default = "minute")]
    pub renewal_period: String,
}

fn minute() -> String {
    "minute".into()
}

/// How the gateway treats personal data in prompts and answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PiiMode {
    #[default]
    None,
    Block,
    Mask,
}

/// Guardrails applied by the gateway on input and output.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guardrails {
    #[serde(default)]
    pub blocked_keywords: Vec<String>,
    #[serde(default)]
    pub pii: PiiMode,
}

/// openapi ServingEndpointConfig.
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
    /// Served entities tried in order when the picked one fails (phase 13).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<String>,
    /// Where the AI gateway writes payload and trace rows (phase 13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inference_table: Option<InferenceTableConfig>,
}

fn yes() -> bool {
    true
}

/// An endpoint or served-entity name: it is an OpenAI `model` and a URL
/// path segment, so only letters, digits, `-` and `_`.
pub fn check_name(what: &str, name: &str) -> Result<(), DomainError> {
    let plain = name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if name.is_empty() || name.len() > MAX_NAME_LEN || !plain {
        return Err(invalid(format!(
            "{what} name {name:?} must be 1 to {MAX_NAME_LEN} letters, digits, '-' or '_'"
        )));
    }
    Ok(())
}

impl ServingConfig {
    /// Validate, and fill an omitted split of a single entity (100 percent).
    pub fn validated(mut self) -> Result<Self, DomainError> {
        self.check_entities()?;
        if self.traffic.is_empty() && self.served_entities.len() == 1 {
            self.traffic = vec![TrafficRoute {
                served_entity: self.served_entities[0].name.clone(),
                percentage: 100,
            }];
        }
        self.check_traffic()?;
        check_limits(&self.rate_limits)?;
        check_fallback(&self.fallback, &self.served_entities)?;
        if let Some(t) = &self.inference_table {
            t.check()?;
        }
        if let Some(g) = &self.guardrails {
            check_guardrails(g)?;
        }
        Ok(self)
    }

    fn check_entities(&self) -> Result<(), DomainError> {
        if self.served_entities.is_empty() || self.served_entities.len() > MAX_ENTITIES {
            return Err(invalid(format!(
                "an endpoint serves 1 to {MAX_ENTITIES} entities"
            )));
        }
        let mut names = BTreeSet::new();
        for e in &self.served_entities {
            check_name("served entity", &e.name)?;
            if !names.insert(e.name.as_str()) {
                return Err(invalid(format!("served entity {} is listed twice", e.name)));
            }
            e.target()?;
            if let Some(m) = &e.external_model {
                let model = m.provider_model.trim();
                if model.is_empty() || model.len() > MAX_MODEL_LEN {
                    return Err(invalid(format!(
                        "served entity {} needs a provider_model",
                        e.name
                    )));
                }
            }
        }
        Ok(())
    }

    fn check_traffic(&self) -> Result<(), DomainError> {
        let mut total = 0u32;
        let mut seen = BTreeSet::new();
        for route in &self.traffic {
            if !self
                .served_entities
                .iter()
                .any(|e| e.name == route.served_entity)
            {
                return Err(invalid(format!(
                    "traffic names {}, which is not a served entity",
                    route.served_entity
                )));
            }
            if !seen.insert(route.served_entity.as_str()) {
                return Err(invalid(format!(
                    "traffic lists {} twice",
                    route.served_entity
                )));
            }
            if route.percentage > 100 {
                return Err(invalid("a traffic percentage is between 0 and 100"));
            }
            total += u32::from(route.percentage);
        }
        if total != 100 {
            return Err(invalid(format!(
                "traffic must split 100 percent across served entities, not {total}"
            )));
        }
        Ok(())
    }

    /// Connections named by the external models, each once.
    pub fn connections(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for e in &self.served_entities {
            if let Ok(EntityTarget::External { connection }) = e.target()
                && !out.contains(&connection)
            {
                out.push(connection);
            }
        }
        out
    }

    /// Registered models named by model-version entities, each once.
    pub fn models(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for e in &self.served_entities {
            if let Ok(EntityTarget::ModelVersion { model }) = e.target()
                && !out.contains(&model)
            {
                out.push(model);
            }
        }
        out
    }
}

fn check_guardrails(g: &Guardrails) -> Result<(), DomainError> {
    if g.blocked_keywords.len() > MAX_KEYWORDS {
        return Err(invalid(format!("at most {MAX_KEYWORDS} blocked keywords")));
    }
    for k in &g.blocked_keywords {
        if k.trim().is_empty() || k.chars().count() > MAX_KEYWORD_LEN {
            return Err(invalid(format!(
                "a blocked keyword is 1 to {MAX_KEYWORD_LEN} characters"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config(v: serde_json::Value) -> Result<ServingConfig, DomainError> {
        serde_json::from_value::<ServingConfig>(v)
            .map_err(|e| invalid(e.to_string()))?
            .validated()
    }

    #[test]
    fn one_entity_gets_all_traffic_and_defaults_apply() {
        let c = config(json!({"served_entities": [
            {"name": "gpt", "external_model": {"connection": "openai", "provider_model": "gpt-x"}}
        ]}))
        .unwrap();
        assert_eq!(
            c.traffic,
            vec![TrafficRoute {
                served_entity: "gpt".into(),
                percentage: 100
            }]
        );
        assert!(c.usage_tracking && !c.payload_logging);
        assert_eq!(c.connections(), vec!["openai"]);
        assert_eq!(
            c.served_entities[0].external_model.as_ref().unwrap().task,
            Task::Chat
        );
    }

    #[test]
    fn the_split_must_total_100_over_known_entities() {
        let two = |a: u8, b: u8, second: &str| {
            config(json!({"served_entities": [
                {"name": "a", "entity_name": "c1", "external_model": {"provider_model": "m"}},
                {"name": "b", "external_model": {"connection": "c2", "provider_model": "m"}}
            ], "traffic": [
                {"served_entity": "a", "percentage": a},
                {"served_entity": second, "percentage": b}
            ]}))
        };
        assert!(two(70, 30, "b").is_ok());
        assert!(two(70, 20, "b").is_err());
        assert!(two(70, 30, "z").is_err());
        assert!(two(70, 30, "a").is_err());
        let c = two(50, 50, "b").unwrap();
        assert_eq!(c.connections(), vec!["c1", "c2"]);
    }

    #[test]
    fn refuses_bad_entities_limits_and_guardrails() {
        let base = |extra: serde_json::Value| {
            let mut v = json!({"served_entities": [
                {"name": "a", "external_model": {"connection": "c", "provider_model": "m"}}
            ]});
            for (k, val) in extra.as_object().unwrap() {
                v[k] = val.clone();
            }
            config(v)
        };
        assert!(base(json!({"rate_limits": [{"key": "endpoint", "calls": 0}]})).is_err());
        assert!(base(json!({"rate_limits": [{"key": "endpoint", "calls": 5}, {"key": "endpoint", "tokens": 9}]})).is_err());
        assert!(base(json!({"rate_limits": [{"key": "principal", "tokens": 9, "renewal_period": "hour"}]})).is_err());
        assert!(base(json!({"guardrails": {"blocked_keywords": [" "]}})).is_err());
        assert!(
            base(json!({"guardrails": {"blocked_keywords": ["secret"], "pii": "mask"}})).is_ok()
        );
        assert!(config(json!({"served_entities": []})).is_err());
        assert!(config(json!({"served_entities": [{"name": "a b", "external_model": {"connection": "c", "provider_model": "m"}}]})).is_err());
        assert!(config(json!({"served_entities": [{"name": "a", "external_model": {"provider_model": "m"}}]})).is_err());
        assert!(
            config(json!({"served_entities": [{"name": "a", "entity_name": "nodots"}]})).is_err()
        );
    }

    #[test]
    fn a_model_version_entity_names_its_model() {
        let c = config(json!({"served_entities": [
            {"name": "v1", "entity_name": "main.ml.churn", "entity_version": "1"}
        ]}))
        .unwrap();
        assert_eq!(c.models(), vec!["main.ml.churn"]);
        assert!(c.connections().is_empty());
    }
}
