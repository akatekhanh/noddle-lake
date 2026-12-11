//! Catalog responses carry `noddle.storage-grant` where saas responses carry
//! storage keys: the loadTable / createTable `config` and
//! `storage-credentials[].config`. These pure functions find the grants in
//! exactly those fields, and only for those calls, and put minted
//! credentials in their place, with the same client settings the metastore
//! sends in saas (R-02). A grant anywhere else (a table or namespace
//! property a caller wrote, say) is data, never minted for.

use crate::ports::MintedCredential;
use hyper::Method;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Iceberg config key of a signed grant (contracts/agent.proto StorageGrant).
pub const STORAGE_GRANT_KEY: &str = "noddle.storage-grant";

/// Whether the response to this call may carry grants: loadTable
/// (`GET .../namespaces/{ns}/tables/{table}`) or createTable
/// (`POST .../namespaces/{ns}/tables`).
pub fn carries_credentials(method: &Method, path: &str) -> bool {
    let segments: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    match segments.as_slice() {
        [.., "namespaces", _, "tables", _] => *method == Method::GET,
        [.., "namespaces", _, "tables"] => *method == Method::POST,
        _ => false,
    }
}

/// The objects where a credential belongs: the top-level `config` and each
/// `storage-credentials[].config`.
fn slots(value: &Value) -> Vec<&Map<String, Value>> {
    let mut slots = Vec::new();
    if let Some(config) = value.get("config").and_then(Value::as_object) {
        slots.push(config);
    }
    let credentials = value.get("storage-credentials").and_then(Value::as_array);
    for item in credentials.into_iter().flatten() {
        if let Some(config) = item.get("config").and_then(Value::as_object) {
            slots.push(config);
        }
    }
    slots
}

fn slots_mut(value: &mut Value) -> Vec<&mut Map<String, Value>> {
    let mut slots = Vec::new();
    let Some(root) = value.as_object_mut() else {
        return slots;
    };
    for (key, child) in root.iter_mut() {
        match (key.as_str(), child) {
            ("config", Value::Object(config)) => slots.push(config),
            ("storage-credentials", Value::Array(items)) => {
                for item in items {
                    if let Some(Value::Object(config)) = item.get_mut("config") {
                        slots.push(config);
                    }
                }
            }
            _ => {}
        }
    }
    slots
}

/// Every distinct grant token in the credential fields, in the order first seen.
pub fn grant_tokens(value: &Value) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for slot in slots(value) {
        if let Some(Value::String(token)) = slot.get(STORAGE_GRANT_KEY)
            && !found.contains(token)
        {
            found.push(token.clone());
        }
    }
    found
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

/// Replaces each grant in the credential fields with the credentials
/// minted for it. A grant with no minted credentials is removed all the same.
pub fn replace_grants(value: &mut Value, minted: &HashMap<String, MintedCredential>) {
    for slot in slots_mut(value) {
        if let Some(Value::String(token)) = slot.remove(STORAGE_GRANT_KEY)
            && let Some(credential) = minted.get(&token)
        {
            slot.extend(credential_config(credential));
        }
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
    fn grants_outside_the_credential_fields_are_data() {
        let mut body = json!({
            "metadata": {"properties": {"noddle.storage-grant": "planted"}},
            "config": {"x": "y"},
            "storage-credentials": [{"prefix": "s3://lake/t/", "config": {}}],
            "nested": {"config": {"noddle.storage-grant": "planted"}}
        });
        assert!(grant_tokens(&body).is_empty());
        let before = body.clone();
        let minted = HashMap::from([("planted".to_string(), minted())]);
        replace_grants(&mut body, &minted);
        assert_eq!(body, before);
    }

    #[test]
    fn only_load_and_create_table_carry_credentials() {
        let base = "/2.1/unity-catalog/iceberg/v1/catalogs/c/namespaces/s";
        assert!(carries_credentials(
            &Method::GET,
            &format!("{base}/tables/t")
        ));
        assert!(carries_credentials(
            &Method::POST,
            &format!("{base}/tables")
        ));
        assert!(carries_credentials(
            &Method::GET,
            "/v1/p/namespaces/s/tables/t/"
        ));
        for (method, path) in [
            (Method::POST, format!("{base}/tables/t")),
            (Method::GET, format!("{base}/tables")),
            (Method::GET, base.to_string()),
            (Method::DELETE, format!("{base}/tables/t")),
            (
                Method::GET,
                "/2.1/unity-catalog/iceberg/v1/config".to_string(),
            ),
            (
                Method::POST,
                "/2.1/unity-catalog/temporary-table-credentials".to_string(),
            ),
        ] {
            assert!(!carries_credentials(&method, &path), "{method} {path}");
        }
    }

    #[test]
    fn unknown_grants_are_dropped_not_passed_on() {
        let mut body = json!({"config": {"noddle.storage-grant": "g2", "x": "y"}});
        replace_grants(&mut body, &HashMap::new());
        assert_eq!(body, json!({"config": {"x": "y"}}));
    }
}
