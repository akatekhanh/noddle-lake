//! Phase 13 gateway settings of a serving endpoint (business-spec
//! ai.ai_gateway): rate limits keyed by endpoint, caller, named user,
//! group or service principal; the ordered fallback list; and the
//! inference tables the AI gateway writes payload and trace rows to.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::config::{RateLimit, ServedEntity};
use lake_kernel::domain::{DomainError, Name};

/// Suffix of the payload table (`<prefix>_payload`).
pub const PAYLOAD_SUFFIX: &str = "_payload";
/// Suffix of the traces table (`<prefix>_traces`).
pub const TRACES_SUFFIX: &str = "_traces";
/// Most characters of a table prefix (the suffix must still fit a name).
const MAX_PREFIX_LEN: usize = 100;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// One limit per (key, named principal); calls or tokens above zero; a
/// named key names someone, the others name no one.
pub(super) fn check_limits(limits: &[RateLimit]) -> Result<(), DomainError> {
    let mut seen = BTreeSet::new();
    for limit in limits {
        if limit.renewal_period != "minute" {
            return Err(invalid("rate limits renew per minute only"));
        }
        if limit.calls.unwrap_or(0) == 0 && limit.tokens.unwrap_or(0) == 0 {
            return Err(invalid("a rate limit needs calls or tokens above 0"));
        }
        let who = limit
            .principal
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty());
        match (limit.key.is_named(), who) {
            (true, None) => {
                return Err(invalid(
                    "a user, group or service_principal rate limit names its principal",
                ));
            }
            (false, Some(_)) => {
                return Err(invalid(
                    "an endpoint or principal rate limit names no principal",
                ));
            }
            _ => {}
        }
        if !seen.insert((limit.key, who.map(str::to_string))) {
            return Err(invalid("one rate limit per key and principal"));
        }
    }
    Ok(())
}

/// Fallback entries are served entities, each once.
pub(super) fn check_fallback(
    fallback: &[String],
    entities: &[ServedEntity],
) -> Result<(), DomainError> {
    let mut seen = BTreeSet::new();
    for name in fallback {
        if !entities.iter().any(|e| &e.name == name) {
            return Err(invalid(format!(
                "fallback names {name}, which is not a served entity"
            )));
        }
        if !seen.insert(name.as_str()) {
            return Err(invalid(format!("fallback lists {name} twice")));
        }
    }
    Ok(())
}

/// openapi InferenceTableConfig.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InferenceTableConfig {
    pub enabled: bool,
    pub catalog: String,
    pub schema: String,
    pub table_prefix: String,
}

impl InferenceTableConfig {
    pub(super) fn check(&self) -> Result<(), DomainError> {
        Name::parse(&self.catalog)?;
        Name::parse(&self.schema)?;
        let plain = self
            .table_prefix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if self.table_prefix.is_empty() || self.table_prefix.len() > MAX_PREFIX_LEN || !plain {
            return Err(invalid(format!(
                "table_prefix must be 1 to {MAX_PREFIX_LEN} letters, digits or '_'"
            )));
        }
        Name::parse(&self.payload_table())?;
        Name::parse(&self.traces_table())?;
        Ok(())
    }

    /// `<prefix>_payload`.
    pub fn payload_table(&self) -> String {
        format!("{}{PAYLOAD_SUFFIX}", self.table_prefix)
    }

    /// `<prefix>_traces`.
    pub fn traces_table(&self) -> String {
        format!("{}{TRACES_SUFFIX}", self.table_prefix)
    }
}

/// The ids of the inference tables an endpoint created (M1 references to
/// catalog tables; None once dropped).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InferenceTables {
    pub payload: Option<uuid::Uuid>,
    pub traces: Option<uuid::Uuid>,
}

/// The current full names of an endpoint's inference tables (for display).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InferenceTableNames {
    pub payload: Option<String>,
    pub traces: Option<String>,
}

/// Which of the two tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InferenceKind {
    Payload,
    Traces,
}

impl InferenceKind {
    /// The table property that marks a table as this endpoint's.
    pub fn property(self) -> &'static str {
        match self {
            InferenceKind::Payload => "noddle.inference_payload_of",
            InferenceKind::Traces => "noddle.inference_traces_of",
        }
    }
}

fn field(id: i64, name: &str, kind: &str, required: bool) -> Value {
    json!({"id": id, "name": name, "required": required, "type": kind})
}

/// Columns of the payload table: (name, Iceberg type, required). The AI
/// gateway writes them in this order.
pub const PAYLOAD_COLUMNS: &[(&str, &str, bool)] = &[
    ("request_id", "string", true),
    ("event_time", "timestamptz", true),
    ("endpoint", "string", true),
    ("served_entity", "string", false),
    ("fallback_from", "string", false),
    ("principal", "string", true),
    ("status", "string", true),
    ("status_code", "int", false),
    ("input_tokens", "long", false),
    ("output_tokens", "long", false),
    ("latency_ms", "long", false),
    ("guardrail", "string", false),
    ("request", "string", false),
    ("response", "string", false),
    ("truncated", "boolean", false),
    ("trace_id", "string", false),
];

/// Columns of the traces table (one row per span).
pub const TRACES_COLUMNS: &[(&str, &str, bool)] = &[
    ("trace_id", "string", true),
    ("span_id", "string", true),
    ("parent_span_id", "string", false),
    ("name", "string", true),
    ("kind", "string", false),
    ("start_time", "timestamptz", true),
    ("start_time_us", "long", true),
    ("end_time_us", "long", true),
    ("status", "string", false),
    ("status_message", "string", false),
    ("attributes", "string", false),
    ("events", "string", false),
    ("service_name", "string", false),
    ("source", "string", true),
    ("endpoint", "string", true),
    ("principal", "string", false),
];

/// The Iceberg schema (JSON) of one of the tables.
pub fn table_schema(kind: InferenceKind) -> Value {
    let columns = match kind {
        InferenceKind::Payload => PAYLOAD_COLUMNS,
        InferenceKind::Traces => TRACES_COLUMNS,
    };
    let fields: Vec<Value> = columns
        .iter()
        .zip(1i64..)
        .map(|((name, kind, required), id)| field(id, name, kind, *required))
        .collect();
    json!({"type": "struct", "schema-id": 0, "fields": fields})
}

#[cfg(test)]
mod tests {
    use super::super::config::ServingConfig;
    use super::*;

    fn config(extra: Value) -> Result<ServingConfig, DomainError> {
        let mut v = json!({"served_entities": [
            {"name": "a", "external_model": {"connection": "c", "provider_model": "m"}},
            {"name": "b", "external_model": {"connection": "c", "provider_model": "n"}}
        ], "traffic": [{"served_entity": "a", "percentage": 30}, {"served_entity": "b", "percentage": 70}]});
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        serde_json::from_value::<ServingConfig>(v)
            .map_err(|e| invalid(e.to_string()))?
            .validated()
    }

    #[test]
    fn named_limits_name_someone_once() {
        assert!(
            config(json!({"rate_limits": [
                {"key": "endpoint", "calls": 100},
                {"key": "principal", "tokens": 1000},
                {"key": "user", "principal": "ann", "calls": 5},
                {"key": "user", "principal": "bob", "calls": 5},
                {"key": "group", "principal": "analysts", "tokens": 50},
                {"key": "service_principal", "principal": "etl-bot", "calls": 9}
            ]}))
            .is_ok()
        );
        for bad in [
            json!([{"key": "user", "calls": 5}]),
            json!([{"key": "group", "principal": " ", "calls": 5}]),
            json!([{"key": "endpoint", "principal": "ann", "calls": 5}]),
            json!([{"key": "user", "principal": "ann", "calls": 5},
                   {"key": "user", "principal": "ann", "tokens": 5}]),
            json!([{"key": "service_principal", "principal": "x"}]),
        ] {
            assert!(config(json!({ "rate_limits": bad })).is_err(), "{bad}");
        }
    }

    #[test]
    fn fallback_lists_served_entities_once() {
        assert!(config(json!({"fallback": ["b", "a"]})).is_ok());
        assert!(config(json!({"fallback": ["z"]})).is_err());
        assert!(config(json!({"fallback": ["a", "a"]})).is_err());
    }

    #[test]
    fn inference_tables_take_a_plain_prefix() {
        let c = config(json!({"inference_table":
            {"enabled": true, "catalog": "main", "schema": "ai", "table_prefix": "chat"}}))
        .unwrap();
        let t = c.inference_table.unwrap();
        assert_eq!(
            (t.payload_table(), t.traces_table()),
            ("chat_payload".into(), "chat_traces".into())
        );
        for prefix in ["", "a-b", "x.y"] {
            let v = json!({"inference_table":
                {"enabled": true, "catalog": "main", "schema": "ai", "table_prefix": prefix}});
            assert!(config(v).is_err(), "{prefix:?}");
        }
    }

    #[test]
    fn schemas_list_every_column_with_ids() {
        let s = table_schema(InferenceKind::Payload);
        let fields = s["fields"].as_array().unwrap();
        assert_eq!(fields.len(), PAYLOAD_COLUMNS.len());
        assert_eq!(fields[0]["id"], 1);
        assert_eq!(fields[1]["type"], "timestamptz");
        let t = table_schema(InferenceKind::Traces);
        assert_eq!(t["fields"].as_array().unwrap().len(), TRACES_COLUMNS.len());
    }
}
