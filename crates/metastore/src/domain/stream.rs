//! The payload of a stream_ingest job (openapi submitJob, business-spec
//! streaming, ADR-031): which KAFKA connection, which topics, which bronze
//! table, and how much one run may read. Parsed once at submit; the stored
//! payload is the normalized form, with every default filled in.

use serde_json::{Value, json};

use lake_kernel::domain::DomainError;

/// At most this many topics per job.
pub const MAX_TOPICS: usize = 16;
/// Records one run reads when the payload names no max_records.
pub const DEFAULT_MAX_RECORDS: u64 = 1_000_000;
/// The largest max_records a payload may ask for.
pub const MAX_RECORDS: u64 = 10_000_000;
/// business-spec streaming.formats.
pub const FORMATS: [&str; 2] = ["raw", "json"];
/// Where a partition with no rows in the table starts.
pub const STARTING_OFFSETS: [&str; 2] = ["earliest", "latest"];

/// A validated stream_ingest payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamIngest {
    pub connection: String,
    pub topics: Vec<String>,
    /// `catalog.schema.table`
    pub target_table: String,
    pub format: String,
    pub starting_offsets: String,
    pub max_records: u64,
}

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// A Kafka topic name: 1-249 of `[A-Za-z0-9._-]`, not `.` or `..`.
pub fn check_topic(topic: &str) -> Result<(), DomainError> {
    let legal = !topic.is_empty()
        && topic.len() <= 249
        && topic != "."
        && topic != ".."
        && topic
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if legal {
        Ok(())
    } else {
        Err(invalid(format!("{topic:?} is not a Kafka topic name")))
    }
}

/// `catalog.schema.table` with plain names (letters, digits, `_`, `-`).
fn check_table(name: &str) -> Result<(), DomainError> {
    let plain = |p: &str| {
        !p.is_empty()
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let parts: Vec<&str> = name.split('.').collect();
    if parts.len() == 3 && parts.iter().all(|p| plain(p)) {
        Ok(())
    } else {
        Err(invalid(format!(
            "target_table {name:?} must be catalog.schema.table"
        )))
    }
}

fn text<'a>(payload: &'a Value, key: &str) -> Result<Option<&'a str>, DomainError> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim()).filter(|s| !s.is_empty())),
        Some(_) => Err(invalid(format!("payload.{key} must be a string"))),
    }
}

/// `payload.key`, one of `allowed`, or `default` when absent.
fn choice(
    payload: &Value,
    key: &str,
    allowed: &[&str],
    default: &str,
) -> Result<String, DomainError> {
    let value = text(payload, key)?.unwrap_or(default);
    if allowed.contains(&value) {
        Ok(value.to_string())
    } else {
        Err(invalid(format!(
            "payload.{key} {value} is not one of {}",
            allowed.join(", ")
        )))
    }
}

impl StreamIngest {
    /// The payload's rules: a connection name; 1-16 distinct topic names;
    /// `catalog.schema.table`; format raw or json (default json);
    /// starting_offsets earliest or latest (default earliest); max_records
    /// 1-10000000 (default 1000000).
    pub fn parse(payload: &Value) -> Result<Self, DomainError> {
        if !payload.is_object() {
            return Err(invalid("a stream_ingest job needs a payload object"));
        }
        let connection = text(payload, "connection")?
            .ok_or_else(|| invalid("a stream_ingest job needs payload.connection"))?
            .to_string();
        let topics: Vec<String> = match payload.get("topics") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|t| t.as_str().map(|s| s.trim().to_string()))
                .collect::<Option<_>>()
                .ok_or_else(|| invalid("payload.topics must be topic names"))?,
            _ => return Err(invalid("a stream_ingest job needs payload.topics")),
        };
        if topics.is_empty() || topics.len() > MAX_TOPICS {
            return Err(invalid(format!(
                "payload.topics names 1 to {MAX_TOPICS} topics"
            )));
        }
        for (i, topic) in topics.iter().enumerate() {
            check_topic(topic)?;
            if topics[..i].contains(topic) {
                return Err(invalid(format!("topic {topic} is named twice")));
            }
        }
        let target_table = text(payload, "target_table")?
            .ok_or_else(|| invalid("a stream_ingest job needs payload.target_table"))?
            .to_string();
        check_table(&target_table)?;
        let max_records = match payload.get("max_records") {
            None | Some(Value::Null) => DEFAULT_MAX_RECORDS,
            Some(v) => v
                .as_u64()
                .filter(|n| (1..=MAX_RECORDS).contains(n))
                .ok_or_else(|| {
                    invalid(format!("payload.max_records must be 1 to {MAX_RECORDS}"))
                })?,
        };
        Ok(Self {
            connection,
            topics,
            target_table,
            format: choice(payload, "format", &FORMATS, "json")?,
            starting_offsets: choice(payload, "starting_offsets", &STARTING_OFFSETS, "earliest")?,
            max_records,
        })
    }

    /// The catalog of the target table.
    pub fn catalog(&self) -> &str {
        self.target_table.split('.').next().unwrap_or_default()
    }

    /// The payload as stored: every field, defaults filled in.
    pub fn to_payload(&self) -> Value {
        json!({
            "connection": self.connection,
            "topics": self.topics,
            "target_table": self.target_table,
            "format": self.format,
            "starting_offsets": self.starting_offsets,
            "max_records": self.max_records,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_fill_in_and_round_trip() {
        let p =
            json!({ "connection": "rp", "topics": ["orders"], "target_table": "c.bronze.orders" });
        let s = StreamIngest::parse(&p).unwrap();
        assert_eq!(
            (s.format.as_str(), s.starting_offsets.as_str()),
            ("json", "earliest")
        );
        assert_eq!((s.max_records, s.catalog()), (DEFAULT_MAX_RECORDS, "c"));
        assert_eq!(StreamIngest::parse(&s.to_payload()).unwrap(), s);
    }

    #[test]
    fn bad_payloads_are_refused() {
        let ok = json!({ "connection": "rp", "topics": ["a"], "target_table": "c.s.t" });
        let cases = [
            ("connection", json!("")),
            ("topics", json!([])),
            ("topics", json!(["a", "a"])),
            ("topics", json!(["bad topic"])),
            ("topics", json!([".."])),
            (
                "topics",
                json!((0..17).map(|i| format!("t{i}")).collect::<Vec<_>>()),
            ),
            ("target_table", json!("s.t")),
            ("target_table", json!("c.s.t;drop")),
            ("format", json!("avro")),
            ("starting_offsets", json!("now")),
            ("max_records", json!(0)),
            ("max_records", json!(MAX_RECORDS + 1)),
            ("max_records", json!("5")),
        ];
        for (key, value) in cases {
            let mut p = ok.clone();
            p[key] = value.clone();
            assert!(StreamIngest::parse(&p).is_err(), "{key}={value}");
        }
        assert!(StreamIngest::parse(&ok).is_ok());
        assert!(StreamIngest::parse(&Value::Null).is_err());
    }
}
