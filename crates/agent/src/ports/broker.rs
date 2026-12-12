//! Kafka-protocol brokers (ADR-031) and the data plane's connection
//! secrets, as stream_ingest jobs use them. The agent dials the broker
//! itself: the worker sandbox has no network.

use crate::domain::stream::{BrokerPassword, BrokerSettings, StreamRecord};

/// Why a broker call failed. Names what failed, never a message's content
/// or the password.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("broker: {message}")]
pub struct BrokerError {
    /// Worth a retry (unreachable, leader moving, timeout).
    pub retryable: bool,
    pub message: String,
}

impl BrokerError {
    pub fn retryable(message: impl Into<String>) -> Self {
        Self {
            retryable: true,
            message: message.into(),
        }
    }

    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            retryable: false,
            message: message.into(),
        }
    }
}

/// Opens sessions to a broker.
#[async_trait::async_trait]
pub trait Broker: Send + Sync {
    /// A session with the broker of `settings`, authenticated with
    /// `password` when the connection uses SASL.
    async fn connect(
        &self,
        settings: &BrokerSettings,
        password: Option<&BrokerPassword>,
    ) -> Result<Box<dyn BrokerSession>, BrokerError>;
}

/// One session: metadata, offsets and fetches. No consumer group: offsets
/// live in the target table.
#[async_trait::async_trait]
pub trait BrokerSession: Send + Sync {
    /// The partitions of `topic`; None when the broker has no such topic.
    async fn partitions(&self, topic: &str) -> Result<Option<Vec<i32>>, BrokerError>;
    /// (earliest offset kept, high watermark) of one partition.
    async fn watermarks(&self, topic: &str, partition: i32) -> Result<(i64, i64), BrokerError>;
    /// Records from `offset` on, up to about `max_bytes`; possibly none.
    async fn fetch(
        &self,
        topic: &str,
        partition: i32,
        offset: i64,
        max_bytes: i32,
    ) -> Result<Vec<StreamRecord>, BrokerError>;
}

/// Secret options of catalog connections, stored in this data plane by
/// putConnectionSecrets (P-BOUNDARY-01). Values are never printed.
pub trait ConnectionSecrets: Send + Sync {
    /// The secret option `key` of connection `connection_id`, if stored.
    fn get(&self, connection_id: &str, key: &str) -> Result<Option<String>, String>;
}
