//! SCIM PatchOp decoding (RFC 7644 section 3.5.2) for groups: add, remove and
//! replace of `members` and `displayName`, with or without a path (`roles`
//! is decoded by scim::roles).

use serde::Deserialize;
use serde_json::Value;

use super::super::error::ScimError;
use crate::domain::GroupChange;
use lake_kernel::application::AppError;

#[derive(Deserialize)]
pub struct PatchRequest {
    #[serde(rename = "Operations", default)]
    pub operations: Vec<PatchOperation>,
}

#[derive(Deserialize)]
pub struct PatchOperation {
    pub op: String,
    pub path: Option<String>,
    #[serde(default)]
    pub value: Value,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Remove,
    Replace,
}

fn bad(msg: impl Into<String>) -> ScimError {
    ScimError(AppError::invalid(msg))
}

fn op(raw: &str) -> Result<Op, ScimError> {
    match raw.to_ascii_lowercase().as_str() {
        "add" => Ok(Op::Add),
        "remove" => Ok(Op::Remove),
        "replace" => Ok(Op::Replace),
        other => Err(bad(format!("unsupported op {other:?}"))),
    }
}

/// `[{"value": "alice"}, ...]` (a single object is accepted too).
fn member_values(v: &Value) -> Result<Vec<String>, ScimError> {
    let items = match v {
        Value::Array(a) => a.clone(),
        Value::Object(_) => vec![v.clone()],
        Value::Null => vec![],
        _ => return Err(bad("members must be a list of {\"value\": <name>}")),
    };
    items
        .iter()
        .map(|m| {
            m.get("value")
                .and_then(Value::as_str)
                .map(String::from)
                .ok_or_else(|| bad("every member needs a value"))
        })
        .collect()
}

/// `members[value eq "alice"]` -> alice
fn member_filter(path: &str) -> Option<String> {
    let inner = path.strip_prefix("members[")?.strip_suffix(']')?;
    let mut parts = inner.splitn(3, ' ');
    let (attr, cmp, value) = (parts.next()?, parts.next()?, parts.next()?);
    (attr == "value" && cmp.eq_ignore_ascii_case("eq"))
        .then(|| value.trim().trim_matches('"').to_string())
}

fn with_path(op: Op, path: &str, value: &Value) -> Result<GroupChange, ScimError> {
    if let Some(member) = member_filter(path) {
        return match op {
            Op::Remove => Ok(GroupChange::RemoveMembers(vec![member])),
            _ => Err(bad("a member filter path is only valid with remove")),
        };
    }
    match (op, path.to_ascii_lowercase().as_str()) {
        (Op::Add, "members") => Ok(GroupChange::AddMembers(member_values(value)?)),
        (Op::Remove, "members") if value.is_null() => Ok(GroupChange::ReplaceMembers(vec![])),
        (Op::Remove, "members") => Ok(GroupChange::RemoveMembers(member_values(value)?)),
        (Op::Replace, "members") => Ok(GroupChange::ReplaceMembers(member_values(value)?)),
        (Op::Add | Op::Replace, "displayname") => value
            .as_str()
            .map(|n| GroupChange::Rename(n.to_string()))
            .ok_or_else(|| bad("displayName must be a string")),
        _ => Err(bad(format!("unsupported path {path:?}"))),
    }
}

/// No path: the value is a partial resource.
fn without_path(op: Op, value: &Value) -> Result<Vec<GroupChange>, ScimError> {
    if op == Op::Remove {
        return Err(bad("remove needs a path"));
    }
    let mut out = Vec::new();
    if let Some(name) = value.get("displayName").and_then(Value::as_str) {
        out.push(GroupChange::Rename(name.to_string()));
    }
    if let Some(members) = value.get("members") {
        let names = member_values(members)?;
        out.push(match op {
            Op::Add => GroupChange::AddMembers(names),
            _ => GroupChange::ReplaceMembers(names),
        });
    }
    Ok(out)
}

/// Decode every operation, in order; roles operations are left to
/// scim::roles.
pub fn changes(req: &PatchRequest) -> Result<Vec<GroupChange>, ScimError> {
    let mut out = Vec::new();
    for o in &req.operations {
        let op = op(&o.op)?;
        match o.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(path) if super::roles::is_roles_path(path) => {}
            Some(path) => out.push(with_path(op, path, &o.value)?),
            None if op == Op::Remove && o.value.get("roles").is_some() => {}
            None => out.extend(without_path(op, &o.value)?),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn decode(v: Value) -> Vec<GroupChange> {
        changes(&serde_json::from_value(v).unwrap()).unwrap_or_else(|e| panic!("{:?}", e.0))
    }

    #[test]
    fn decodes_the_common_client_shapes() {
        let got = decode(json!({ "Operations": [
            { "op": "add", "path": "members", "value": [{ "value": "alice" }] },
            { "op": "Remove", "path": "members[value eq \"bob\"]" },
            { "op": "replace", "value": { "displayName": "eng2" } },
        ]}));
        assert_eq!(
            got,
            vec![
                GroupChange::AddMembers(vec!["alice".into()]),
                GroupChange::RemoveMembers(vec!["bob".into()]),
                GroupChange::Rename("eng2".into()),
            ]
        );
        let bad = serde_json::from_value(json!({ "Operations": [{ "op": "move" }] })).unwrap();
        assert!(changes(&bad).is_err());
    }
}
