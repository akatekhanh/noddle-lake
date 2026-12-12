//! The dev stack's Redpanda (dev/compose.yaml, ADR-031) as the phase-11
//! tests use it: topics and records through its plaintext Kafka listener,
//! a SCRAM user per test through its admin API, and the SASL listener's
//! address for KAFKA connections. Everything is bound to 127.0.0.1.

use anyhow::{Context, Result, ensure};
use lake_e2e::harness::{Env, unique};
use rskafka::client::partition::{Compression, UnknownTopicHandling};
use rskafka::client::{Client, ClientBuilder};
use rskafka::record::Record;
use serde_json::json;
use std::collections::BTreeMap;

pub struct Redpanda {
    client: Client,
    /// `host:port` of the SASL/SCRAM listener (LAKE_REDPANDA_SASL_BROKERS).
    pub sasl_brokers: String,
    admin: String,
}

impl Redpanda {
    pub async fn connect() -> Result<Self> {
        let env = Env::load();
        let plain = env.or("LAKE_REDPANDA_BROKERS", "127.0.0.1:19092");
        let client = ClientBuilder::new(vec![plain.clone()])
            .build()
            .await
            .with_context(|| {
                format!("Redpanda at {plain}: docker compose -f dev/compose.yaml up -d redpanda")
            })?;
        Ok(Self {
            client,
            sasl_brokers: env.or("LAKE_REDPANDA_SASL_BROKERS", "127.0.0.1:19093"),
            admin: format!(
                "http://127.0.0.1:{}",
                env.or("LAKE_REDPANDA_ADMIN_PORT", "19644")
            ),
        })
    }

    /// A new topic with `partitions` partitions; its name.
    pub async fn topic(&self, partitions: i32) -> Result<String> {
        let name = unique("orders").replace('_', "-");
        self.client
            .controller_client()?
            .create_topic(&name, partitions, 1, 5_000)
            .await
            .context("create topic")?;
        Ok(name)
    }

    /// Appends `{"n": i}` for each i in `range`, partition `i % partitions`.
    pub async fn produce(
        &self,
        topic: &str,
        partitions: i32,
        range: std::ops::Range<i64>,
    ) -> Result<()> {
        let mut by_partition: BTreeMap<i32, Vec<Record>> = BTreeMap::new();
        for i in range {
            let partition = i32::try_from(i % i64::from(partitions))?;
            by_partition.entry(partition).or_default().push(Record {
                key: Some(format!("k{i}").into_bytes()),
                value: Some(json!({ "n": i }).to_string().into_bytes()),
                headers: BTreeMap::new(),
                timestamp: chrono::Utc::now(),
            });
        }
        for (partition, records) in by_partition {
            let client = self
                .client
                .partition_client(topic, partition, UnknownTopicHandling::Retry)
                .await?;
            client
                .produce(records, Compression::NoCompression)
                .await
                .context("produce")?;
        }
        Ok(())
    }

    /// A SCRAM-SHA-256 user with a random password; (user, password).
    pub async fn scram_user(&self) -> Result<(String, String)> {
        let user = unique("ingest");
        let password = format!("pw-{}", uuid::Uuid::new_v4().simple());
        let body = json!({ "username": user, "password": password, "algorithm": "SCRAM-SHA-256" });
        let reply = reqwest::Client::new()
            .post(format!("{}/v1/security/users", self.admin))
            .json(&body)
            .send()
            .await
            .context("Redpanda admin API")?;
        let status = reply.status();
        ensure!(status.is_success(), "create SCRAM user: HTTP {status}");
        Ok((user, password))
    }
}
