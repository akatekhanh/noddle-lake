//! stream_ingest jobs (agent.proto StreamIngestSpec, business-spec
//! streaming, ADR-031): the spec, the broker settings read from the KAFKA
//! connection's non-secret options, and the offset plan of one run.
//!
//! Offsets live in the target table: each partition is read from the
//! offset after the last one the table holds (rows `_offset`, or the
//! table property `noddle.stream.next.<topic>.<partition>` written in the
//! same commit) up to the high watermark seen at start. Rows and that
//! property commit together, so a retried run starts where the last
//! committed one ended.

pub mod sql;

use std::collections::BTreeMap;

/// The option of the spec that names the connection's secret namespace
/// (the metastore adds it to the connection's options).
pub const CONNECTION_ID: &str = "connection_id";
/// The secret option holding the SASL password (business-spec
/// streaming.connection.secret_options).
pub const SASL_PASSWORD: &str = "sasl_password";
/// The largest max_records a spec may carry (openapi submitJob).
pub const MAX_RECORDS: u64 = 10_000_000;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StreamError {
    #[error("stream_ingest: {0}")]
    Invalid(String),
}

fn invalid(msg: impl Into<String>) -> StreamError {
    StreamError::Invalid(msg.into())
}

/// How a message is kept (business-spec streaming.formats).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Key and value as bytes (BLOB).
    Raw,
    /// Key and value as text (VARCHAR); decoding is a later transform.
    Json,
}

/// Where a partition the table holds nothing of starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Earliest,
    Latest,
}

/// agent.proto StreamIngestSpec, as received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamIngest {
    pub connection: String,
    pub options: BTreeMap<String, String>,
    pub topics: Vec<String>,
    /// `catalog.schema.table`
    pub target_table: String,
    pub format: String,
    pub starting_offsets: String,
    pub max_records: u64,
}

/// A spec after its rules: what the run needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub settings: BrokerSettings,
    pub topics: Vec<String>,
    pub format: Format,
    pub start: Start,
    pub max_records: u64,
}

/// A Kafka topic name: 1-249 of `[A-Za-z0-9._-]`, not `.` or `..`.
pub fn check_topic(topic: &str) -> Result<(), StreamError> {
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

impl StreamIngest {
    /// The spec's rules (openapi submitJob); a bad spec fails the job.
    pub fn checked(&self) -> Result<Checked, StreamError> {
        if self.topics.is_empty() || self.topics.len() > 16 {
            return Err(invalid("a job reads 1 to 16 topics"));
        }
        for topic in &self.topics {
            check_topic(topic)?;
        }
        let format = match self.format.as_str() {
            "" | "json" => Format::Json,
            "raw" => Format::Raw,
            other => return Err(invalid(format!("format {other} is not raw or json"))),
        };
        let start = match self.starting_offsets.as_str() {
            "" | "earliest" => Start::Earliest,
            "latest" => Start::Latest,
            other => {
                return Err(invalid(format!(
                    "starting_offsets {other} is not earliest or latest"
                )));
            }
        };
        if !(1..=MAX_RECORDS).contains(&self.max_records) {
            return Err(invalid(format!("max_records must be 1 to {MAX_RECORDS}")));
        }
        Ok(Checked {
            settings: BrokerSettings::from_options(&self.options)?,
            topics: self.topics.clone(),
            format,
            start,
            max_records: self.max_records,
        })
    }
}

/// security_protocol of a KAFKA connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Plaintext,
    SaslPlaintext,
    Ssl,
    SaslSsl,
}

impl Protocol {
    pub fn tls(self) -> bool {
        matches!(self, Self::Ssl | Self::SaslSsl)
    }

    pub fn sasl(self) -> bool {
        matches!(self, Self::SaslPlaintext | Self::SaslSsl)
    }
}

/// sasl_mechanism of a KAFKA connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mechanism {
    Plain,
    ScramSha256,
    ScramSha512,
}

/// How to reach the broker; no secret (the password is read separately).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokerSettings {
    pub bootstrap: Vec<String>,
    pub protocol: Protocol,
    /// Set exactly when the protocol is a SASL one.
    pub sasl: Option<(Mechanism, String)>,
    /// The connection's id: its namespace in the secret store.
    pub connection_id: String,
}

impl BrokerSettings {
    /// From the connection's options (the catalog checked them at create).
    pub fn from_options(options: &BTreeMap<String, String>) -> Result<Self, StreamError> {
        let get = |k: &str| options.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
        let bootstrap: Vec<String> = get("bootstrap_servers")
            .ok_or_else(|| invalid("the connection has no bootstrap_servers"))?
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let protocol = match get("security_protocol").unwrap_or("PLAINTEXT") {
            "PLAINTEXT" => Protocol::Plaintext,
            "SASL_PLAINTEXT" => Protocol::SaslPlaintext,
            "SSL" => Protocol::Ssl,
            "SASL_SSL" => Protocol::SaslSsl,
            other => return Err(invalid(format!("security_protocol {other} is unknown"))),
        };
        let sasl = if protocol.sasl() {
            let mechanism = match get("sasl_mechanism") {
                Some("PLAIN") => Mechanism::Plain,
                Some("SCRAM-SHA-256") => Mechanism::ScramSha256,
                Some("SCRAM-SHA-512") => Mechanism::ScramSha512,
                _ => return Err(invalid("the connection has no usable sasl_mechanism")),
            };
            let user = get("username").ok_or_else(|| invalid("the connection has no username"))?;
            Some((mechanism, user.to_string()))
        } else {
            None
        };
        let connection_id = get(CONNECTION_ID)
            .ok_or_else(|| invalid("the spec names no connection id"))?
            .to_string();
        Ok(Self {
            bootstrap,
            protocol,
            sasl,
            connection_id,
        })
    }
}

/// The SASL password of a connection; never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct BrokerPassword(String);

impl BrokerPassword {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for BrokerPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BrokerPassword(<redacted>)")
    }
}

/// One partition of a topic.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartitionKey {
    pub topic: String,
    pub partition: i32,
}

impl PartitionKey {
    pub fn new(topic: &str, partition: i32) -> Self {
        Self {
            topic: topic.to_string(),
            partition,
        }
    }

    /// `topic/partition`, as the summary names it.
    pub fn label(&self) -> String {
        format!("{}/{}", self.topic, self.partition)
    }
}

/// What one run reads of a partition: offsets `from..to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartitionPlan {
    pub key: PartitionKey,
    pub from: i64,
    /// The high watermark seen at start (exclusive).
    pub to: i64,
    /// Offsets the broker no longer keeps between the table's cursor and
    /// the partition's earliest offset (retention): they cannot be read.
    pub lost: i64,
    /// The table holds nothing of this partition yet.
    pub fresh: bool,
}

/// The plan of one partition: from the table's cursor (the next offset to
/// read), or `start` when the table holds nothing of it; never before the
/// earliest offset the broker keeps nor after the high watermark.
pub fn plan_partition(
    key: PartitionKey,
    cursor: Option<i64>,
    (earliest, high): (i64, i64),
    start: Start,
) -> PartitionPlan {
    let wanted = match (cursor, start) {
        (Some(next), _) => next,
        (None, Start::Earliest) => earliest,
        (None, Start::Latest) => high,
    };
    let from = wanted.clamp(earliest.min(high), high);
    PartitionPlan {
        key,
        lost: (earliest - wanted).max(0),
        from,
        to: high,
        fresh: cursor.is_none(),
    }
}

/// One message as fetched; key and value are M2 (never logged).
#[derive(Clone, PartialEq, Eq)]
pub struct StreamRecord {
    pub offset: i64,
    /// Milliseconds since the epoch; negative = none.
    pub timestamp_ms: i64,
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
}

impl std::fmt::Debug for StreamRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamRecord")
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

impl StreamRecord {
    pub fn bytes(&self) -> u64 {
        let len = |b: &Option<Vec<u8>>| b.as_ref().map_or(0, Vec::len) as u64;
        len(&self.key) + len(&self.value)
    }
}

#[cfg(test)]
mod tests;
