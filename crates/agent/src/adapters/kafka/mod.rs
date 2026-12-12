//! Kafka-protocol brokers through rskafka (ADR-031): pure Rust, TLS through
//! rustls, SASL PLAIN and SCRAM. No consumer group: stream_ingest jobs keep
//! their offsets in the target table, so the agent only lists partitions,
//! reads watermarks and fetches. Errors name what failed - never a record,
//! never the password.

pub mod secrets;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rskafka::BackoffConfig;
use rskafka::client::error::{Error as KafkaError, ProtocolError};
use rskafka::client::partition::{OffsetAt, PartitionClient, UnknownTopicHandling};
use rskafka::client::{Client, ClientBuilder, Credentials, SaslConfig};
use tokio::sync::Mutex;

use crate::domain::stream::{BrokerPassword, BrokerSettings, Mechanism, StreamRecord};
use crate::ports::{Broker, BrokerError, BrokerSession};

/// How long one broker call may keep retrying before the job fails
/// (retryably: the control plane uses the job's remaining attempts).
const CALL_DEADLINE: Duration = Duration::from_secs(30);
/// How long a fetch waits for records the broker does not have yet.
const FETCH_WAIT_MS: i32 = 500;

/// The agent's broker client.
#[derive(Clone, Debug)]
pub struct KafkaBroker {
    /// How long one call keeps retrying.
    deadline: Duration,
}

impl Default for KafkaBroker {
    fn default() -> Self {
        Self {
            deadline: CALL_DEADLINE,
        }
    }
}

impl KafkaBroker {
    /// A client whose calls give up after `deadline`.
    pub fn with_deadline(deadline: Duration) -> Self {
        Self { deadline }
    }
}

/// A rustls client configuration trusting the public web PKI roots.
fn tls_config() -> Result<Arc<rustls::ClientConfig>, BrokerError> {
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // ring, not aws-lc-rs: no C/cmake build in the agent's runtime tree.
    // rustls 0.23.48 deprecates ring's provider only for lacking
    // post-quantum key exchange; classic TLS 1.2/1.3 suites are unchanged.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| BrokerError::fatal("TLS setup failed"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

fn sasl_config(
    settings: &BrokerSettings,
    password: Option<&BrokerPassword>,
) -> Result<Option<SaslConfig>, BrokerError> {
    let Some((mechanism, user)) = &settings.sasl else {
        return Ok(None);
    };
    let password = password.ok_or_else(|| BrokerError::fatal("no SASL password"))?;
    let credentials = Credentials::new(user.clone(), password.expose().to_string());
    Ok(Some(match mechanism {
        Mechanism::Plain => SaslConfig::Plain(credentials),
        Mechanism::ScramSha256 => SaslConfig::ScramSha256(credentials),
        Mechanism::ScramSha512 => SaslConfig::ScramSha512(credentials),
    }))
}

/// Errors that a later attempt cannot fix.
fn is_fatal(code: ProtocolError) -> bool {
    matches!(
        code,
        ProtocolError::TopicAuthorizationFailed
            | ProtocolError::ClusterAuthorizationFailed
            | ProtocolError::SaslAuthenticationFailed
            | ProtocolError::UnsupportedSaslMechanism
            | ProtocolError::IllegalSaslState
            | ProtocolError::InvalidTopicException
    )
}

/// What failed, without the client's request or response details.
fn classify(e: KafkaError) -> BrokerError {
    match e {
        KafkaError::ServerError { protocol_error, .. } if is_fatal(protocol_error) => {
            BrokerError::fatal(format!("the broker refused: {protocol_error:?}"))
        }
        KafkaError::ServerError { protocol_error, .. } => {
            BrokerError::retryable(format!("the broker answered {protocol_error:?}"))
        }
        KafkaError::Connection(c) => match c {
            rskafka::ConnectionError::SaslFailed(_) => {
                BrokerError::fatal("SASL authentication failed")
            }
            _ => BrokerError::retryable("cannot reach the broker"),
        },
        KafkaError::Timeout | KafkaError::RetryFailed(_) => {
            BrokerError::retryable("the broker did not answer in time")
        }
        KafkaError::Request(_) | KafkaError::InvalidResponse(_) => {
            BrokerError::retryable("the broker's answer was not understood")
        }
        _ => BrokerError::retryable("broker call failed"),
    }
}

#[async_trait::async_trait]
impl Broker for KafkaBroker {
    async fn connect(
        &self,
        settings: &BrokerSettings,
        password: Option<&BrokerPassword>,
    ) -> Result<Box<dyn BrokerSession>, BrokerError> {
        let backoff = BackoffConfig {
            deadline: Some(self.deadline),
            ..BackoffConfig::default()
        };
        let mut builder = ClientBuilder::new(settings.bootstrap.clone())
            .client_id("noddle-lake-agent")
            .backoff_config(backoff);
        if settings.protocol.tls() {
            builder = builder.tls_config(tls_config()?);
        }
        if let Some(sasl) = sasl_config(settings, password)? {
            builder = builder.sasl_config(sasl);
        }
        let client = tokio::time::timeout(self.deadline, builder.build())
            .await
            .map_err(|_| BrokerError::retryable("the broker did not answer in time"))?
            .map_err(classify)?;
        Ok(Box::new(KafkaSession {
            client,
            partitions: Mutex::new(HashMap::new()),
        }))
    }
}

/// One client; a partition client per partition, made on first use.
struct KafkaSession {
    client: Client,
    partitions: Mutex<HashMap<(String, i32), Arc<PartitionClient>>>,
}

impl KafkaSession {
    async fn partition(
        &self,
        topic: &str,
        partition: i32,
    ) -> Result<Arc<PartitionClient>, BrokerError> {
        let mut cache = self.partitions.lock().await;
        if let Some(c) = cache.get(&(topic.to_string(), partition)) {
            return Ok(c.clone());
        }
        let made = self
            .client
            .partition_client(topic, partition, UnknownTopicHandling::Error)
            .await
            .map_err(classify)?;
        let made = Arc::new(made);
        cache.insert((topic.to_string(), partition), made.clone());
        Ok(made)
    }
}

#[async_trait::async_trait]
impl BrokerSession for KafkaSession {
    async fn partitions(&self, topic: &str) -> Result<Option<Vec<i32>>, BrokerError> {
        let topics = self.client.list_topics().await.map_err(classify)?;
        Ok(topics
            .into_iter()
            .find(|t| t.name == topic)
            .map(|t| t.partitions.into_iter().collect()))
    }

    async fn watermarks(&self, topic: &str, partition: i32) -> Result<(i64, i64), BrokerError> {
        let client = self.partition(topic, partition).await?;
        let earliest = client
            .get_offset(OffsetAt::Earliest)
            .await
            .map_err(classify)?;
        let high = client
            .get_offset(OffsetAt::Latest)
            .await
            .map_err(classify)?;
        Ok((earliest, high))
    }

    async fn fetch(
        &self,
        topic: &str,
        partition: i32,
        offset: i64,
        max_bytes: i32,
    ) -> Result<Vec<StreamRecord>, BrokerError> {
        let client = self.partition(topic, partition).await?;
        let (records, _high) = client
            .fetch_records(offset, 1..max_bytes.max(2), FETCH_WAIT_MS)
            .await
            .map_err(classify)?;
        Ok(records
            .into_iter()
            .map(|r| StreamRecord {
                offset: r.offset,
                timestamp_ms: r.record.timestamp.timestamp_millis(),
                key: r.record.key,
                value: r.record.value,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::stream::Protocol;

    fn settings(sasl: Option<(Mechanism, String)>) -> BrokerSettings {
        BrokerSettings {
            bootstrap: vec!["127.0.0.1:1".into()],
            protocol: if sasl.is_some() {
                Protocol::SaslSsl
            } else {
                Protocol::Plaintext
            },
            sasl,
            connection_id: "c".into(),
        }
    }

    #[test]
    fn sasl_needs_the_password_and_maps_each_mechanism() {
        assert!(sasl_config(&settings(None), None).unwrap().is_none());
        let scram = settings(Some((Mechanism::ScramSha512, "u".into())));
        assert!(sasl_config(&scram, None).is_err());
        let pw = BrokerPassword::new("pw");
        assert!(matches!(
            sasl_config(&scram, Some(&pw)).unwrap(),
            Some(SaslConfig::ScramSha512(c)) if c.username == "u"
        ));
        assert!(tls_config().is_ok());
    }

    #[test]
    fn refusals_are_final_and_outages_are_retried() {
        let server = |code| KafkaError::ServerError {
            protocol_error: code,
            error_message: Some("secret detail".into()),
            request: rskafka::client::error::RequestContext::Topic("t".into()),
            response: None,
            is_virtual: false,
        };
        let refused = classify(server(ProtocolError::TopicAuthorizationFailed));
        assert!(!refused.retryable);
        assert!(!refused.message.contains("secret detail"));
        assert!(classify(server(ProtocolError::LeaderNotAvailable)).retryable);
        assert!(classify(KafkaError::Timeout).retryable);
    }

    #[tokio::test]
    async fn an_unreachable_broker_fails_retryably() {
        let broker = KafkaBroker::with_deadline(Duration::from_secs(2));
        let got = tokio::time::timeout(
            Duration::from_secs(20),
            broker.connect(&settings(None), None),
        )
        .await
        .expect("connect gives up within its deadline");
        assert!(matches!(got, Err(e) if e.retryable));
    }
}
