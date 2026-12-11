//! Settings for tests and the bootstrap: process env first, then the repo's
//! `.env` (local placeholders only; never committed).

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::PathBuf;

pub fn repo_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().unwrap_or(root)
}

#[derive(Clone, Debug, Default)]
pub struct Env {
    file: HashMap<String, String>,
}

impl Env {
    /// Reads `<repo>/.env` (or `$LAKE_ENV_FILE`) if present.
    pub fn load() -> Self {
        let path = std::env::var("LAKE_ENV_FILE")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo_root().join(".env"));
        let mut file = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    file.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
                }
            }
        }
        Self { file }
    }

    pub fn opt(&self, key: &str) -> Option<String> {
        std::env::var(key)
            .ok()
            .filter(|v| !v.is_empty())
            .or_else(|| self.file.get(key).cloned())
    }

    pub fn get(&self, key: &str) -> Result<String> {
        self.opt(key)
            .with_context(|| format!("{key} is not set (env or .env); run dev/bootstrap.sh"))
    }

    pub fn or(&self, key: &str, default: &str) -> String {
        self.opt(key).unwrap_or_else(|| default.to_string())
    }

    /// The RustFS S3/STS endpoint of the dev stack.
    pub fn s3_endpoint(&self) -> String {
        self.opt("LAKE_S3_ENDPOINT")
            .unwrap_or_else(|| format!("http://127.0.0.1:{}", self.or("RUSTFS_PORT", "9100")))
    }

    pub fn region(&self) -> String {
        self.or("LAKE_S3_REGION", "us-east-1")
    }

    pub fn bucket(&self) -> String {
        self.or("LAKE_S3_BUCKET", "lake")
    }

    /// ClickHouse HTTP endpoint of the dev stack.
    pub fn clickhouse_url(&self) -> String {
        self.opt("LAKE_CLICKHOUSE_URL").unwrap_or_else(|| {
            format!(
                "http://127.0.0.1:{}",
                self.or("CLICKHOUSE_HTTP_PORT", "8123")
            )
        })
    }

    pub fn clickhouse_user(&self) -> String {
        self.or("LAKE_CLICKHOUSE_USER", "lake_admin")
    }

    pub fn clickhouse_password(&self) -> Result<String> {
        self.opt("LAKE_CLICKHOUSE_PASSWORD")
            .map_or_else(|| self.get("CLICKHOUSE_PASSWORD"), Ok)
    }
}
