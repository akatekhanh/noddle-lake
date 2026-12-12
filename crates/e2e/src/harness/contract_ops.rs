//! Every operation of contracts/openapi.yaml - `paths` and
//! `x-planned-operations` - with placeholder path parameters, so a test
//! can call all of them with one token (AC-TEN-02, AC-TEN-03). Operations
//! served by another component (`x-served-by`) are left out.

use super::env::repo_root;
use crate::clients::metastore::Api;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use serde_yaml::Value as Yaml;

const METHODS: &[&str] = &["get", "post", "put", "patch", "delete"];
/// Placeholder for uuid path parameters: an id no object has.
pub const NO_ID: &str = "00000000-0000-0000-0000-00000000e2e5";
/// Placeholder for name path parameters.
const NO_NAME: &str = "e2e_no_such_object";

/// One operation, ready to call.
#[derive(Clone, Debug)]
pub struct Operation {
    pub id: String,
    pub method: String,
    /// The contract path with placeholders filled in (after `/api`).
    pub path: String,
    /// Accepts the platform token (no `security` override, or one naming it).
    pub platform_token: bool,
}

impl Operation {
    /// Under /1.0/platform (the platform and deployments operations).
    pub fn is_platform(&self) -> bool {
        self.path.starts_with("/1.0/platform/")
    }
}

/// `{param}` segments replaced: ids by NO_ID, anything else by NO_NAME.
fn fill(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        let name = &rest[open + 1..open + close];
        out.push_str(if name == "id" || name.ends_with("_id") {
            NO_ID
        } else {
            NO_NAME
        });
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

fn takes_platform_token(op: &Yaml) -> bool {
    let Some(security) = op.get("security").and_then(Yaml::as_sequence) else {
        return true;
    };
    security.iter().any(|s| s.get("platformToken").is_some())
}

fn collect(section: &Yaml, into: &mut Vec<Operation>) {
    let Some(paths) = section.as_mapping() else {
        return;
    };
    for (path, item) in paths {
        let Some(path) = path.as_str() else { continue };
        for method in METHODS {
            let Some(op) = item.get(*method) else {
                continue;
            };
            if op.get("x-served-by").is_some() {
                continue;
            }
            let id = op.get("operationId").and_then(Yaml::as_str);
            into.push(Operation {
                id: id.unwrap_or(path).to_string(),
                method: method.to_uppercase(),
                path: fill(path),
                platform_token: takes_platform_token(op),
            });
        }
    }
}

/// Every metastore operation of the contract (implemented and planned).
pub fn operations() -> Result<Vec<Operation>> {
    let file = repo_root().join("contracts/openapi.yaml");
    let text =
        std::fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
    let doc: Yaml = serde_yaml::from_str(&text).context("parse openapi.yaml")?;
    let mut ops = Vec::new();
    for section in ["paths", "x-planned-operations"] {
        if let Some(s) = doc.get(section) {
            collect(s, &mut ops);
        }
    }
    Ok(ops)
}

/// Calls `op` as `api` (an empty JSON body for writes).
pub async fn call(api: &Api, op: &Operation) -> Result<(u16, Value)> {
    let body = match op.method.as_str() {
        "GET" | "DELETE" => None,
        _ => Some(json!({})),
    };
    api.call(&op.method, &op.path, body, &[]).await
}

/// Calls every op in `ops` as `api`; returns those whose status is not
/// `status`, with what came back.
pub async fn not_answering(
    api: &Api,
    ops: &[Operation],
    status: u16,
) -> Result<Vec<(String, u16, Value)>> {
    let mut wrong = Vec::new();
    for op in ops {
        let (s, v) = call(api, op).await?;
        if s != status {
            wrong.push((format!("{} {} {}", op.id, op.method, op.path), s, v));
        }
    }
    Ok(wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_fill_ids_and_names() {
        assert_eq!(
            fill("/1.0/platform/accounts/{id}"),
            format!("/1.0/platform/accounts/{NO_ID}")
        );
        assert_eq!(
            fill("/2.1/unity-catalog/permissions/{securable_type}/{full_name}"),
            format!("/2.1/unity-catalog/permissions/{NO_NAME}/{NO_NAME}")
        );
    }

    #[test]
    fn the_contract_lists_the_phase_five_operations() {
        let ops = operations().unwrap();
        for id in ["createAccount", "getAccountSummary", "registerDataPlane"] {
            assert!(ops.iter().any(|o| o.id == id), "{id} missing");
        }
        assert!(
            !ops.iter().any(|o| o.id == "runServingQuery"),
            "served by the gateway"
        );
        let resolve = ops.iter().find(|o| o.id == "resolvePolicies").unwrap();
        assert!(!resolve.platform_token);
    }
}
