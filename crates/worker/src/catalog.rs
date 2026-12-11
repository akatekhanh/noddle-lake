//! The Iceberg REST attach spec as a value object that renders its SQL.
//!
//! R-02: the worker never creates an S3 secret or names a storage endpoint.
//! With vended credentials, DuckDB takes credentials *and* the endpoint from
//! the metastore's loadTable `config` (s3.endpoint, s3.path-style-access,
//! s3.region).

use crate::sql::{ident, literal};

/// How the catalog hands out storage access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessDelegation {
    /// loadTable returns short-lived, prefix-scoped credentials (P-CRED-01).
    VendedCredentials,
}

impl AccessDelegation {
    fn as_sql(self) -> &'static str {
        match self {
            Self::VendedCredentials => "vended_credentials",
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct AttachSpec {
    pub endpoint: String,
    /// UC catalog name, sent as the Iceberg `warehouse`.
    pub warehouse: String,
    pub alias: String,
    token: String,
    pub delegation: AccessDelegation,
    /// Name of the connection-scoped (TEMPORARY) secret holding the token.
    pub secret_name: String,
}

impl std::fmt::Debug for AttachSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachSpec")
            .field("endpoint", &self.endpoint)
            .field("warehouse", &self.warehouse)
            .field("alias", &self.alias)
            .field("delegation", &self.delegation)
            .finish_non_exhaustive()
    }
}

impl AttachSpec {
    pub fn new(endpoint: &str, warehouse: &str, alias: &str, token: &str) -> Self {
        Self {
            endpoint: endpoint.trim_end_matches('/').to_string(),
            warehouse: warehouse.to_string(),
            alias: alias.to_string(),
            token: token.to_string(),
            delegation: AccessDelegation::VendedCredentials,
            secret_name: "lake_catalog_token".to_string(),
        }
    }

    /// A TEMPORARY secret: lives in this connection's memory only, never on
    /// disk (R-08, together with allow_persistent_secrets=false).
    pub fn secret_sql(&self) -> String {
        format!(
            "CREATE OR REPLACE TEMPORARY SECRET {} (TYPE ICEBERG, TOKEN {})",
            ident(&self.secret_name),
            literal(&self.token)
        )
    }

    /// Removes the token from a message (DuckDB errors may echo statements).
    pub fn redact(&self, msg: &str) -> String {
        if self.token.is_empty() {
            msg.to_string()
        } else {
            msg.replace(&self.token, "<redacted>")
        }
    }

    pub fn attach_sql(&self) -> String {
        format!(
            "ATTACH {} AS {} (TYPE ICEBERG, SECRET {}, ENDPOINT {}, ACCESS_DELEGATION_MODE {})",
            literal(&self.warehouse),
            ident(&self.alias),
            ident(&self.secret_name),
            literal(&self.endpoint),
            literal(self.delegation.as_sql())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> AttachSpec {
        AttachSpec::new(
            "http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg/",
            "sales",
            "lake",
            "devjob:o'neil",
        )
    }

    #[test]
    fn renders_connection_scoped_secret() {
        assert_eq!(
            spec().secret_sql(),
            "CREATE OR REPLACE TEMPORARY SECRET \"lake_catalog_token\" (TYPE ICEBERG, TOKEN 'devjob:o''neil')"
        );
    }

    #[test]
    fn renders_attach_with_vended_credentials_and_no_storage_settings() {
        let sql = spec().attach_sql();
        assert_eq!(
            sql,
            "ATTACH 'sales' AS \"lake\" (TYPE ICEBERG, SECRET \"lake_catalog_token\", \
             ENDPOINT 'http://127.0.0.1:8480/api/2.1/unity-catalog/iceberg', \
             ACCESS_DELEGATION_MODE 'vended_credentials')"
        );
        let lower = sql.to_lowercase();
        for forbidden in ["s3", "key_id", "region", "url_style", "use_ssl"] {
            assert!(
                !lower.contains(forbidden),
                "R-02: attach must not carry {forbidden}"
            );
        }
    }

    #[test]
    fn redacts_token_from_messages() {
        assert_eq!(
            spec().redact("bad devjob:o'neil here"),
            "bad <redacted> here"
        );
    }

    #[test]
    fn debug_hides_token() {
        assert!(!format!("{:?}", spec()).contains("neil"));
    }
}
