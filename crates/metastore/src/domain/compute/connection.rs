//! How an attached engine plugs into the catalog (business-spec compute,
//! ADR-027): the compute principal's credential and the engine settings to
//! paste.
//!
//! Authentication (the simplest form the existing token edge supports):
//! the engine presents a static bearer token
//! `compute:<client_id>:<client_secret>` on every UC and Iceberg REST call -
//! Spark's `spark.sql.catalog.<name>.token`, Trino's
//! `iceberg.rest-catalog.oauth2.token`. The metastore keeps only the
//! SHA-256 of the secret; rotateComputeSecret issues a new one and the old
//! one stops working. The principal is an external engine: it needs
//! EXTERNAL USE SCHEMA, gets only short-lived vended credentials, and reads
//! policy-protected tables only through marts (AC-COMP-05).

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::Engine;

/// Bearer-token prefix of a compute principal.
pub const TOKEN_PREFIX: &str = "compute:";
/// Where the secret goes in the settings shown to the owner.
pub const SECRET_PLACEHOLDER: &str = "<client_secret>";

/// The bearer token an attached engine presents.
pub fn bearer_token(client_id: Uuid, secret: &str) -> String {
    format!("{TOKEN_PREFIX}{client_id}:{secret}")
}

/// `<client_id>:<client_secret>` after the prefix, split; None when malformed.
pub fn parse_credential(rest: &str) -> Option<(Uuid, &str)> {
    let (id, secret) = rest.split_once(':')?;
    let id = Uuid::parse_str(id).ok()?;
    (!secret.is_empty()).then_some((id, secret))
}

/// A new secret from 256 random bits (two random UUIDs' bytes), hex.
pub fn secret_from(a: Uuid, b: Uuid) -> String {
    let mut bytes = a.as_bytes().to_vec();
    bytes.extend_from_slice(b.as_bytes());
    format!("nls_{}", hex::encode(Sha256::digest(&bytes)))
}

/// What the metastore stores for a secret.
pub fn secret_hash(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

/// Compare a presented secret with the stored hash in constant time.
pub fn secret_matches(secret: &str, stored_hash: &str) -> bool {
    let ours = secret_hash(secret);
    if ours.len() != stored_hash.len() {
        return false;
    }
    let diff = ours
        .bytes()
        .zip(stored_hash.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b));
    diff == 0
}

/// The catalog endpoints an engine calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogUrls {
    pub uc_url: String,
    pub iceberg_rest_url: String,
}

impl CatalogUrls {
    /// UC and Iceberg REST under the metastore's public base URL.
    pub fn under(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        CatalogUrls {
            uc_url: format!("{base}/api/2.1/unity-catalog"),
            iceberg_rest_url: format!("{base}/api/2.1/unity-catalog/iceberg"),
        }
    }
}

/// Engine settings for each catalog, with the secret left as a placeholder:
/// `spark.sql.catalog.<name>.*` for Spark, one Trino iceberg connector
/// catalog file per catalog (`etc/catalog/<name>.properties`) for Trino.
pub fn properties(
    engine: Engine,
    endpoints: &CatalogUrls,
    client_id: Uuid,
    catalogs: &[String],
) -> BTreeMap<String, String> {
    let token = bearer_token(client_id, SECRET_PLACEHOLDER);
    let mut out = BTreeMap::new();
    match engine {
        Engine::Spark => {
            out.insert(
                "spark.sql.extensions".into(),
                "org.apache.iceberg.spark.extensions.IcebergSparkSessionExtensions".into(),
            );
            for c in catalogs {
                spark_catalog(&mut out, c, &endpoints.iceberg_rest_url, &token);
            }
        }
        Engine::Trino => {
            for c in catalogs {
                let file = trino_catalog(c, &endpoints.iceberg_rest_url, &token);
                out.insert(format!("etc/catalog/{}.properties", trino_name(c)), file);
            }
        }
        Engine::Duckdb => {}
    }
    out
}

fn spark_catalog(out: &mut BTreeMap<String, String>, catalog: &str, uri: &str, token: &str) {
    let key = |suffix: &str| format!("spark.sql.catalog.{catalog}{suffix}");
    out.insert(key(""), "org.apache.iceberg.spark.SparkCatalog".into());
    out.insert(key(".type"), "rest".into());
    out.insert(key(".uri"), uri.into());
    out.insert(key(".warehouse"), catalog.into());
    out.insert(key(".token"), token.into());
    out.insert(
        key(".header.X-Iceberg-Access-Delegation"),
        "vended-credentials".into(),
    );
}

/// Trino catalog names are lowercase identifiers.
fn trino_name(catalog: &str) -> String {
    catalog
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn trino_catalog(catalog: &str, uri: &str, token: &str) -> String {
    [
        "connector.name=iceberg".to_string(),
        "iceberg.catalog.type=rest".to_string(),
        format!("iceberg.rest-catalog.uri={uri}"),
        format!("iceberg.rest-catalog.warehouse={catalog}"),
        "iceberg.rest-catalog.security=OAUTH2".to_string(),
        format!("iceberg.rest-catalog.oauth2.token={token}"),
        "iceberg.rest-catalog.vended-credentials-enabled=true".to_string(),
        "fs.native-s3.enabled=true".to_string(),
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoints() -> CatalogUrls {
        CatalogUrls::under("https://lake.example.test/")
    }

    #[test]
    fn endpoints_sit_under_the_api() {
        let e = endpoints();
        assert_eq!(e.uc_url, "https://lake.example.test/api/2.1/unity-catalog");
        assert_eq!(
            e.iceberg_rest_url,
            "https://lake.example.test/api/2.1/unity-catalog/iceberg"
        );
    }

    // covers("AC-COMP-05")
    #[test]
    fn spark_settings_use_iceberg_rest_with_vended_credentials() {
        let id = Uuid::from_u128(1);
        let p = properties(Engine::Spark, &endpoints(), id, &["sales".into()]);
        assert_eq!(p["spark.sql.catalog.sales.type"], "rest");
        assert_eq!(
            p["spark.sql.catalog.sales.uri"],
            "https://lake.example.test/api/2.1/unity-catalog/iceberg"
        );
        assert_eq!(p["spark.sql.catalog.sales.warehouse"], "sales");
        assert_eq!(
            p["spark.sql.catalog.sales.header.X-Iceberg-Access-Delegation"],
            "vended-credentials"
        );
        assert_eq!(
            p["spark.sql.catalog.sales.token"],
            format!("compute:{id}:<client_secret>")
        );
        assert!(p.values().all(|v| !v.contains("nls_")), "no secret");
    }

    #[test]
    fn trino_settings_are_one_catalog_file_per_catalog() {
        let id = Uuid::from_u128(2);
        let p = properties(Engine::Trino, &endpoints(), id, &["Sales-EU".into()]);
        let file = &p["etc/catalog/sales_eu.properties"];
        assert!(file.contains("connector.name=iceberg"));
        assert!(file.contains("iceberg.catalog.type=rest"));
        assert!(file.contains("iceberg.rest-catalog.warehouse=Sales-EU"));
        assert!(file.contains(&format!("oauth2.token=compute:{id}:<client_secret>")));
    }

    #[test]
    fn secrets_are_stored_as_hashes_and_parsed_from_tokens() {
        let secret = secret_from(Uuid::from_u128(3), Uuid::from_u128(4));
        assert!(secret.starts_with("nls_") && secret.len() == 68);
        let hash = secret_hash(&secret);
        assert!(secret_matches(&secret, &hash));
        assert!(!secret_matches("nls_other", &hash));
        let id = Uuid::from_u128(5);
        let token = bearer_token(id, &secret);
        let rest = token.strip_prefix(TOKEN_PREFIX).unwrap();
        assert_eq!(parse_credential(rest), Some((id, secret.as_str())));
        assert_eq!(parse_credential("not-a-uuid:x"), None);
        assert_eq!(parse_credential(&format!("{id}:")), None);
    }
}
