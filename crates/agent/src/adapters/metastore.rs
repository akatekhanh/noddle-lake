//! The metastore's UC API, asked as the job's principal (its catalog token).

use crate::domain::job::CatalogToken;
use crate::ports::{DirectoryError, TableDirectory};
use serde_json::Value;

pub struct Metastore {
    http: reqwest::Client,
    base: String,
}

impl Metastore {
    pub fn new(http: reqwest::Client, base: &str) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_string(),
        }
    }

    /// Iceberg REST base the workers attach.
    pub fn iceberg_endpoint(base: &str) -> String {
        format!(
            "{}/api/2.1/unity-catalog/iceberg",
            base.trim_end_matches('/')
        )
    }
}

#[async_trait::async_trait]
impl TableDirectory for Metastore {
    async fn table_id(
        &self,
        full_name: &str,
        token: &CatalogToken,
    ) -> Result<String, DirectoryError> {
        let url = format!("{}/api/2.1/unity-catalog/tables/{full_name}", self.base);
        let response = self
            .http
            .get(&url)
            .bearer_auth(token.expose())
            .send()
            .await
            .map_err(|e| DirectoryError(format!("metastore unreachable: {e}")))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|e| DirectoryError(format!("getTable answered no JSON: {e}")))?;
        if !status.is_success() {
            let code = body["error_code"].as_str().unwrap_or("error");
            return Err(DirectoryError(format!(
                "getTable {full_name}: {status} {code}"
            )));
        }
        body["table_id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| DirectoryError(format!("getTable {full_name}: no table_id")))
    }
}
