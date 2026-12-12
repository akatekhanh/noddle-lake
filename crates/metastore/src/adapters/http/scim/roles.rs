//! SCIM `roles` of users, service principals and groups (openapi ScimUser,
//! ScimServicePrincipal, ScimGroup roles; ScimPatchOp path `roles`): only
//! account_admin exists (AC-ID-03).

use serde_json::{Value, json};

use super::super::error::ScimError;
use crate::domain::account_admin::{ACCOUNT_ADMIN_ROLE, names_account_admin};
use lake_kernel::application::AppError;

/// The resource's `roles` value.
pub fn roles_json(account_admin: bool) -> Value {
    if account_admin {
        json!([{ "value": ACCOUNT_ADMIN_ROLE }])
    } else {
        json!([])
    }
}

/// Whether a patch path is about roles: `roles` or `roles[value eq "..."]`.
pub fn is_roles_path(path: &str) -> bool {
    let p = path.trim().to_ascii_lowercase();
    p == "roles" || p.starts_with("roles[")
}

fn bad(msg: impl Into<String>) -> ScimError {
    ScimError(AppError::invalid(msg))
}

/// `roles[value eq "account_admin"]` names the role; any other filter is refused.
fn filter_names_account_admin(path: &str) -> Result<bool, ScimError> {
    let inner = path
        .trim()
        .get("roles[".len()..)
        .and_then(|r| r.strip_suffix(']'))
        .ok_or_else(|| bad(format!("unsupported path {path:?}")))?;
    let mut parts = inner.splitn(3, ' ');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("value"), Some(cmp), Some(v)) if cmp.eq_ignore_ascii_case("eq") => {
            let v = v.trim().trim_matches('"');
            if v == ACCOUNT_ADMIN_ROLE {
                Ok(true)
            } else {
                Err(bad(format!(
                    "{v} is not a role; only {ACCOUNT_ADMIN_ROLE} exists"
                )))
            }
        }
        _ => Err(bad(format!("unsupported path {path:?}"))),
    }
}

/// What one operation does to account_admin: Some(true) gives it,
/// Some(false) takes it away, None leaves it.
fn one(op: &str, path: Option<&str>, value: &Value) -> Result<Option<bool>, ScimError> {
    let op = op.to_ascii_lowercase();
    let (path_names, value) = match path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) if is_roles_path(p) && p.contains('[') => (filter_names_account_admin(p)?, value),
        Some(p) if is_roles_path(p) => (false, value),
        Some(_) => return Ok(None),
        None => match value.get("roles") {
            Some(roles) => (false, roles),
            None => return Ok(None),
        },
    };
    let named = path_names || names_account_admin(value).map_err(|e| bad(e.to_string()))?;
    match op.as_str() {
        "add" if named => Ok(Some(true)),
        "add" => Ok(None),
        "replace" => Ok(Some(named)),
        // `remove` of roles with no value clears them all.
        "remove" if named || value.is_null() => Ok(Some(false)),
        "remove" => Ok(None),
        other => Err(bad(format!("unsupported op {other:?}"))),
    }
}

/// The account_admin change of a patch's operations (the last one wins).
pub fn role_change<'a>(
    ops: impl IntoIterator<Item = (&'a str, Option<&'a str>, &'a Value)>,
) -> Result<Option<bool>, ScimError> {
    let mut change = None;
    for (op, path, value) in ops {
        if let Some(c) = one(op, path, value)? {
            change = Some(c);
        }
    }
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(op: &str, path: Option<&str>, value: Value) -> Option<bool> {
        role_change([(op, path, &value)]).unwrap_or_else(|e| panic!("{:?}", e.0))
    }

    #[test]
    fn reads_the_ways_clients_spell_a_roles_change() {
        let admin = json!([{ "value": "account_admin" }]);
        assert_eq!(change("add", Some("roles"), admin.clone()), Some(true));
        assert_eq!(change("Replace", Some("roles"), admin.clone()), Some(true));
        assert_eq!(change("replace", Some("roles"), json!([])), Some(false));
        assert_eq!(change("remove", Some("roles"), admin.clone()), Some(false));
        assert_eq!(change("remove", Some("roles"), Value::Null), Some(false));
        let filter = Some("roles[value eq \"account_admin\"]");
        assert_eq!(change("remove", filter, Value::Null), Some(false));
        assert_eq!(change("add", None, json!({ "roles": admin })), Some(true));
        assert_eq!(change("replace", Some("displayName"), json!("x")), None);
        assert_eq!(change("add", None, json!({ "displayName": "x" })), None);
        let other = json!([{ "value": "owner" }]);
        assert!(role_change([("add", Some("roles"), &other)]).is_err());
        assert!(roles_json(true)[0]["value"] == "account_admin");
        assert_eq!(roles_json(false), json!([]));
    }
}
