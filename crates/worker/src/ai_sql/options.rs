//! ai_query's options: a JSON object string.
//!
//! - `fail_on_error` (default true): false returns STRUCT(response,
//!   error_message) with each row's error instead of failing (needs a
//!   constant options argument: it picks the function's return type).
//! - `response_format`: a JSON schema object, or an OpenAI
//!   `response_format` object (`{"type": "json_schema", ...}` or
//!   `{"type": "json_object"}`); the response is then JSON text.
//! - `max_tokens`, `temperature`: passed to the model.
//! - `max_rows`: lowers this statement's AI row guard (never raises it).

use serde_json::{Map, Value, json};

const FUNCTION: &str = "ai_query";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueryOptions {
    pub fail_on_error: bool,
    pub response_format: Option<Value>,
    pub max_tokens: Option<u64>,
    pub temperature: Option<f64>,
    pub max_rows: Option<u64>,
}

fn invalid(detail: impl Into<String>) -> super::AiError {
    super::AiError::invalid(FUNCTION, detail)
}

impl QueryOptions {
    /// Parse the options string; None or blank is the defaults.
    pub fn parse(raw: Option<&str>) -> Result<Self, super::AiError> {
        let mut out = QueryOptions {
            fail_on_error: true,
            ..Default::default()
        };
        let Some(raw) = raw.map(str::trim).filter(|r| !r.is_empty()) else {
            return Ok(out);
        };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
            return Err(invalid("options must be a JSON object string"));
        };
        for (key, value) in &map {
            out.apply(key, value)?;
        }
        Ok(out)
    }

    fn apply(&mut self, key: &str, value: &Value) -> Result<(), super::AiError> {
        let bad = || invalid(format!("options.{key} has the wrong type"));
        match key {
            "fail_on_error" | "failOnError" => {
                self.fail_on_error = value.as_bool().ok_or_else(bad)?
            }
            "response_format" | "responseFormat" => {
                self.response_format = Some(response_format(value).ok_or_else(bad)?);
            }
            "max_tokens" => {
                self.max_tokens = Some(value.as_u64().filter(|n| *n > 0).ok_or_else(bad)?)
            }
            "temperature" => {
                self.temperature = Some(
                    value
                        .as_f64()
                        .filter(|t| (0.0..=2.0).contains(t))
                        .ok_or_else(bad)?,
                );
            }
            "max_rows" => self.max_rows = Some(value.as_u64().filter(|n| *n > 0).ok_or_else(bad)?),
            other => {
                return Err(invalid(format!(
                    "unknown option {other}; use fail_on_error, response_format, max_tokens, temperature or max_rows"
                )));
            }
        }
        Ok(())
    }

    /// Model parameters for a chat body.
    pub fn apply_to(&self, body: &mut Value) {
        if let Some(f) = &self.response_format {
            body["response_format"] = f.clone();
        }
        if let Some(n) = self.max_tokens {
            body["max_tokens"] = json!(n);
        }
        if let Some(t) = self.temperature {
            body["temperature"] = json!(t);
        }
    }
}

/// An OpenAI response_format from a JSON schema or a response_format
/// object (a JSON string holding either is accepted too).
fn response_format(value: &Value) -> Option<Value> {
    let value = match value {
        Value::String(s) => serde_json::from_str::<Value>(s).ok()?,
        other => other.clone(),
    };
    let obj: &Map<String, Value> = value.as_object()?;
    match obj.get("type").and_then(Value::as_str) {
        Some("json_schema" | "json_object" | "text") => Some(value),
        _ => Some(json!({
            "type": "json_schema",
            "json_schema": { "name": "response", "schema": value, "strict": true }
        })),
    }
}

/// True when a constant options string turns fail_on_error off (the
/// rewrite then picks the STRUCT-returning variant).
pub fn returns_errors(raw: &str) -> bool {
    QueryOptions::parse(Some(raw)).is_ok_and(|o| !o.fail_on_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_parsing() {
        let d = QueryOptions::parse(None).unwrap();
        assert!(d.fail_on_error);
        let o = QueryOptions::parse(Some(
            r#"{"fail_on_error": false, "max_tokens": 64, "temperature": 0.2, "max_rows": 10}"#,
        ))
        .unwrap();
        assert!(!o.fail_on_error);
        assert_eq!((o.max_tokens, o.max_rows), (Some(64), Some(10)));
        assert!(returns_errors(r#"{"fail_on_error": false}"#));
        assert!(!returns_errors(r#"{"fail_on_error": true}"#));
        assert!(!returns_errors("not json"));
    }

    #[test]
    fn refuses_bad_options() {
        for raw in [
            "[1]",
            r#"{"x": 1}"#,
            r#"{"max_rows": 0}"#,
            r#"{"temperature": 9}"#,
        ] {
            let e = QueryOptions::parse(Some(raw)).unwrap_err();
            assert!(
                e.to_string()
                    .starts_with("INVALID_PARAMETER_VALUE: ai_query: "),
                "{e}"
            );
        }
    }

    #[test]
    fn wraps_a_bare_schema_as_json_schema() {
        let o = QueryOptions::parse(Some(
            r#"{"response_format": {"type": "object", "properties": {"a": {"type": "string"}}}}"#,
        ))
        .unwrap();
        let mut body = json!({});
        o.apply_to(&mut body);
        assert_eq!(body["response_format"]["type"], "json_schema");
        assert_eq!(
            body["response_format"]["json_schema"]["schema"]["type"],
            "object"
        );
        let passthrough =
            QueryOptions::parse(Some(r#"{"response_format": {"type": "json_object"}}"#)).unwrap();
        assert_eq!(
            passthrough.response_format,
            Some(json!({"type": "json_object"}))
        );
    }
}
