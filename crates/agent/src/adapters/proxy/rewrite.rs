//! Catalog responses carry `noddle.storage-grant` where saas responses carry
//! storage keys (the loadTable `config` and `storage-credentials[].config`).
//! These pure functions find the grants and put minted credentials in their
//! place, with the same client settings the metastore sends in saas (R-02).

use crate::ports::MintedCredential;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Iceberg config key of a signed grant (contracts/agent.proto StorageGrant).
pub const STORAGE_GRANT_KEY: &str = "noddle.storage-grant";

/// Every distinct grant token in `value`, in the order first seen.
pub fn grant_tokens(value: &Value) -> Vec<String> {
    let mut found = Vec::new();
    collect(value, &mut found);
    found
}

fn collect(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(token)) = map.get(STORAGE_GRANT_KEY)
                && !found.contains(token)
            {
                found.push(token.clone());
            }
            for child in map.values() {
                collect(child, found);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect(child, found);
            }
        }
        _ => {}
    }
}

/// Client configuration for minted credentials.
pub fn credential_config(c: &MintedCredential) -> Map<String, Value> {
    let pairs = [
        ("s3.endpoint", c.endpoint.clone()),
        ("s3.path-style-access", "true".to_string()),
        ("s3.region", c.region.clone()),
        ("client.region", c.region.clone()),
        ("s3.access-key-id", c.access_key_id.clone()),
        ("s3.secret-access-key", c.secret_access_key.clone()),
        ("s3.session-token", c.session_token.clone()),
        (
            "s3.session-token-expires-at-ms",
            c.expires_at_unix_ms.to_string(),
        ),
    ];
    let mut config = Map::new();
    for (key, value) in pairs {
        config.insert(key.to_string(), Value::String(value));
    }
    config
}

/// Replaces each grant in `value` with the credentials minted for it.
/// A grant with no minted credentials is removed all the same.
pub fn replace_grants(value: &mut Value, minted: &HashMap<String, MintedCredential>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(token)) = map.remove(STORAGE_GRANT_KEY)
                && let Some(credential) = minted.get(&token)
            {
                map.extend(credential_config(credential));
            }
            for child in map.values_mut() {
                replace_grants(child, minted);
            }
        }
        Value::Array(items) => {
            for child in items {
                replace_grants(child, minted);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn minted() -> MintedCredential {
        MintedCredential {
            access_key_id: "AK".into(),
            secret_access_key: "SK".into(),
            session_token: "ST".into(),
            expires_at_unix_ms: 42,
            endpoint: "http://127.0.0.1:9100".into(),
            region: "us-east-1".into(),
        }
    }

    #[test]
    fn swaps_every_grant_for_minted_keys() {
        let mut body = json!({
            "metadata": {"format-version": 2},
            "config": {"noddle.storage-grant": "g1"},
            "storage-credentials": [
                {"prefix": "s3://lake/t/", "config": {"noddle.storage-grant": "g1"}}
            ]
        });
        assert_eq!(grant_tokens(&body), vec!["g1".to_string()]);
        let minted = HashMap::from([("g1".to_string(), minted())]);
        replace_grants(&mut body, &minted);
        assert!(grant_tokens(&body).is_empty());
        assert_eq!(body["config"]["s3.access-key-id"], json!("AK"));
        let nested = &body["storage-credentials"][0]["config"];
        assert_eq!(nested["s3.session-token"], json!("ST"));
        assert_eq!(nested["s3.endpoint"], json!("http://127.0.0.1:9100"));
        assert_eq!(body["metadata"], json!({"format-version": 2}));
    }

    #[test]
    fn unknown_grants_are_dropped_not_passed_on() {
        let mut body = json!({"config": {"noddle.storage-grant": "g2", "x": "y"}});
        replace_grants(&mut body, &HashMap::new());
        assert_eq!(body, json!({"config": {"x": "y"}}));
    }
}
