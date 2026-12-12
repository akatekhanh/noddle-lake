//! What a workspace purge may delete in this data plane (ADR-039, account
//! purge). The control plane names the managed storage prefixes; the agent
//! still refuses anything outside the tenant's own layout, because a wrong
//! prefix here deletes data no one can bring back. External locations are
//! never named, so a prefix outside the plane's bucket is refused too. Pure.

use crate::domain::serving::WorkspaceDatabase;
use uuid::Uuid;

/// A workspace purge as the control plane asks for it (JobSpec
/// `workspace_purge`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspacePurgeSpec {
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    /// `s3://<the plane's bucket>/<prefix>/` of managed storage.
    pub storage_prefixes: Vec<String>,
    /// Drop the workspace's serving database, reader and staging tables.
    pub serving: bool,
}

/// A checked purge: what is deleted, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurgePlan {
    /// Distinct prefixes, none nested under another, sorted.
    pub prefixes: Vec<String>,
    /// The serving database and reader to drop, when asked for.
    pub serving: Option<WorkspaceDatabase>,
}

/// Why a purge is refused as a whole (nothing is deleted).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PurgeRuleError {
    #[error(
        "INVALID_PARAMETER_VALUE: purge prefix {0:?} is not an s3:// location in this plane's bucket"
    )]
    OtherBucket(String),
    #[error(
        "INVALID_PARAMETER_VALUE: purge prefix {0:?} must end with '/' and have no empty, '.' or '..' segments"
    )]
    Malformed(String),
    #[error(
        "INVALID_PARAMETER_VALUE: purge prefix {0:?} is not under the account's, a catalog root's or the workspace's backup layout"
    )]
    OutsideTenant(String),
}

/// Validate a purge against the plane's own `bucket`: every prefix is
/// `s3://<bucket>/<key>/` with at least two key segments, under
/// `accounts/<account>/`, `metastore/<uuid>/` (the legacy catalog root
/// layout) or `oltp-backups/<workspace>/`. Duplicates and nested prefixes
/// collapse into the outermost one.
pub fn plan(spec: &WorkspacePurgeSpec, bucket: &str) -> Result<PurgePlan, PurgeRuleError> {
    let mut prefixes = Vec::with_capacity(spec.storage_prefixes.len());
    for prefix in &spec.storage_prefixes {
        let key = key_in_bucket(prefix, bucket)?;
        let segments = key_segments(prefix, key)?;
        if !tenant_root(&segments, spec) {
            return Err(PurgeRuleError::OutsideTenant(prefix.clone()));
        }
        prefixes.push(prefix.clone());
    }
    let serving = spec
        .serving
        .then(|| workspace_database(spec.workspace_id))
        .flatten();
    Ok(PurgePlan {
        prefixes: outermost(prefixes),
        serving,
    })
}

/// The key part of `s3://<bucket>/<key>`, when the bucket is the plane's.
fn key_in_bucket<'a>(prefix: &'a str, bucket: &str) -> Result<&'a str, PurgeRuleError> {
    let refused = || PurgeRuleError::OtherBucket(prefix.to_string());
    let rest = prefix.strip_prefix("s3://").ok_or_else(refused)?;
    let (named, key) = rest.split_once('/').ok_or_else(refused)?;
    if bucket.is_empty() || named != bucket {
        return Err(refused());
    }
    Ok(key)
}

/// The key's segments: it ends with exactly one '/', has two segments at
/// least, and none is empty, `.` or `..` or holds a control character or a
/// backslash.
fn key_segments<'a>(prefix: &str, key: &'a str) -> Result<Vec<&'a str>, PurgeRuleError> {
    let refused = || PurgeRuleError::Malformed(prefix.to_string());
    let body = key.strip_suffix('/').ok_or_else(refused)?;
    let segments: Vec<&str> = body.split('/').collect();
    let bad = |s: &&str| {
        s.is_empty() || *s == "." || *s == ".." || s.chars().any(|c| c.is_control() || c == '\\')
    };
    if segments.len() < 2 || segments.iter().any(bad) {
        return Err(refused());
    }
    Ok(segments)
}

/// Whether the first two segments are one of the tenant's roots.
fn tenant_root(segments: &[&str], spec: &WorkspacePurgeSpec) -> bool {
    match (segments[0], segments[1]) {
        ("accounts", id) => id == spec.account_id.to_string(),
        ("metastore", id) => canonical_uuid(id),
        ("oltp-backups", id) => id == spec.workspace_id.to_string(),
        _ => false,
    }
}

/// A lower-case hyphenated uuid, as the control plane writes them.
fn canonical_uuid(text: &str) -> bool {
    Uuid::parse_str(text).is_ok_and(|id| id.to_string() == text)
}

fn workspace_database(workspace: Uuid) -> Option<WorkspaceDatabase> {
    WorkspaceDatabase::for_workspace(&workspace.to_string()).ok()
}

/// Sorted, distinct, and without a prefix that lies under another one
/// (every prefix ends with '/', so `starts_with` respects segments).
fn outermost(mut prefixes: Vec<String>) -> Vec<String> {
    prefixes.sort();
    prefixes.dedup();
    let mut kept: Vec<String> = Vec::with_capacity(prefixes.len());
    for prefix in prefixes {
        if !kept.iter().any(|outer| prefix.starts_with(outer.as_str())) {
            kept.push(prefix);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUCKET: &str = "lake";

    fn spec(prefixes: &[String]) -> WorkspacePurgeSpec {
        WorkspacePurgeSpec {
            account_id: Uuid::from_u128(0xabcdef),
            workspace_id: Uuid::from_u128(2),
            storage_prefixes: prefixes.to_vec(),
            serving: false,
        }
    }

    fn account() -> String {
        Uuid::from_u128(0xabcdef).to_string()
    }

    #[test]
    fn tenant_roots_are_accepted() {
        let (a, w, m) = (account(), Uuid::from_u128(2), Uuid::from_u128(9));
        let ok = [
            format!("s3://lake/accounts/{a}/"),
            format!("s3://lake/accounts/{a}/catalogs/c1/"),
            format!("s3://lake/metastore/{m}/"),
            format!("s3://lake/metastore/{m}/tables/t/"),
            format!("s3://lake/oltp-backups/{w}/"),
        ];
        let p = plan(&spec(&ok), BUCKET).unwrap();
        assert_eq!(p.prefixes.len(), 3, "the nested prefixes collapse");
        assert_eq!(p.serving, None);
    }

    #[test]
    fn anything_outside_the_tenant_is_refused() {
        let (a, other) = (account(), Uuid::from_u128(7));
        let upper = a.to_uppercase();
        let cases = [
            (format!("s3://other/accounts/{a}/"), "bucket"),
            (format!("lake/accounts/{a}/"), "bucket"),
            ("s3://lake".to_string(), "bucket"),
            (format!("s3://lake/accounts/{a}"), "malformed"),
            ("s3://lake/".to_string(), "malformed"),
            ("s3://lake/accounts/".to_string(), "malformed"),
            ("s3://lake/metastore/".to_string(), "malformed"),
            (format!("s3://lake/accounts/{a}//x/"), "malformed"),
            (format!("s3://lake/accounts/{a}/../x/"), "malformed"),
            (format!("s3://lake/accounts/{a}/./"), "malformed"),
            (format!("s3://lake/accounts/{a}/x//"), "malformed"),
            (format!("s3://lake//accounts/{a}/"), "malformed"),
            (format!("s3://lake/accounts/{a}/a\\b/"), "malformed"),
            (format!("s3://lake/accounts/{other}/"), "tenant"),
            (format!("s3://lake/accounts/{upper}/"), "tenant"),
            ("s3://lake/metastore/not-a-uuid/".to_string(), "tenant"),
            (format!("s3://lake/oltp-backups/{other}/"), "tenant"),
            (format!("s3://lake/volumes/{a}/"), "tenant"),
            (format!("s3://lake/x/accounts/{a}/"), "tenant"),
        ];
        for (prefix, kind) in cases {
            let mixed = [format!("s3://lake/accounts/{a}/"), prefix.clone()];
            let err = plan(&spec(&mixed), BUCKET).unwrap_err();
            let got = match err {
                PurgeRuleError::OtherBucket(_) => "bucket",
                PurgeRuleError::Malformed(_) => "malformed",
                PurgeRuleError::OutsideTenant(_) => "tenant",
            };
            assert_eq!(got, kind, "{prefix}");
        }
        assert!(plan(&spec(&[format!("s3://lake/accounts/{a}/")]), "").is_err());
    }

    #[test]
    fn duplicates_and_nested_prefixes_collapse() {
        let a = account();
        let prefixes = [
            format!("s3://lake/accounts/{a}/catalogs/c1/t/"),
            format!("s3://lake/accounts/{a}/catalogs/c1/"),
            format!("s3://lake/accounts/{a}/catalogs/c1/"),
            format!("s3://lake/accounts/{a}/catalogs/c10/"),
        ];
        let p = plan(&spec(&prefixes), BUCKET).unwrap();
        assert_eq!(
            p.prefixes,
            vec![
                format!("s3://lake/accounts/{a}/catalogs/c1/"),
                format!("s3://lake/accounts/{a}/catalogs/c10/"),
            ]
        );
    }

    #[test]
    fn serving_names_the_workspace_database() {
        let mut s = spec(&[]);
        s.serving = true;
        let p = plan(&s, BUCKET).unwrap();
        let db = p.serving.unwrap();
        assert_eq!(db.database, format!("ws_{}", Uuid::from_u128(2).simple()));
        assert_eq!(db.reader, format!("{}_ro", db.database));
        assert!(p.prefixes.is_empty());
    }
}
