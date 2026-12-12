//! Managed storage a drop leaves behind (R-21). Dropping a catalog removes
//! its rows, grants and tuples but deletes no object in storage: each
//! managed prefix it held is recorded as an orphan, for the purge or an
//! orphan reconciler to remove later. External data (external tables and
//! volumes, external locations) is the customer's and is never recorded.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::objects::VolumeType;
use super::{ObjectSpec, SecurableKind, Table, UcObject};

/// One managed prefix left in storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageOrphan {
    pub id: Uuid,
    /// `s3://bucket/prefix/`, with a trailing slash.
    pub location: String,
    /// The securable that held it (catalog, table, volume, registered_model).
    pub securable: SecurableKind,
    pub securable_id: Uuid,
    pub full_name: String,
    /// The operation that left it (`deleteCatalog`).
    pub reason: String,
    pub recorded_at: DateTime<Utc>,
    pub recorded_by: String,
}

/// A managed prefix found while dropping, before it is recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftBehind {
    pub location: String,
    pub securable: SecurableKind,
    pub securable_id: Uuid,
    pub full_name: String,
}

/// `location` with exactly one trailing slash.
fn as_prefix(location: &str) -> String {
    format!("{}/", location.trim_end_matches('/'))
}

impl LeftBehind {
    /// A managed table's prefix; None for a foreign or external table.
    pub fn of_table(t: &Table) -> Option<Self> {
        (t.table_type == "MANAGED" && !t.storage_location.is_empty()).then(|| LeftBehind {
            location: as_prefix(&t.storage_location),
            securable: SecurableKind::Table,
            securable_id: t.id,
            full_name: t.full_name(),
        })
    }

    /// A managed volume's or a model's prefix; None for anything else.
    pub fn of_object(o: &UcObject) -> Option<Self> {
        let location = match &o.spec {
            ObjectSpec::Volume {
                volume_type: VolumeType::Managed,
                storage_location,
            }
            | ObjectSpec::RegisteredModel {
                storage_location, ..
            } => storage_location,
            _ => return None,
        };
        (!location.is_empty()).then(|| LeftBehind {
            location: as_prefix(location),
            securable: o.kind(),
            securable_id: o.id,
            full_name: o.full_name(),
        })
    }
}

/// The prefixes worth recording: the catalog root, and each child prefix
/// that is not under it (a child under the root is covered by the root).
pub fn outside_root(root: &str, left: Vec<LeftBehind>) -> Vec<LeftBehind> {
    let root = as_prefix(root);
    left.into_iter()
        .filter(|l| root == "/" || !l.location.starts_with(&root))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(location: &str) -> LeftBehind {
        LeftBehind {
            location: location.into(),
            securable: SecurableKind::Table,
            securable_id: Uuid::nil(),
            full_name: "c.s.t".into(),
        }
    }

    #[test]
    fn children_under_the_root_are_covered_by_it() {
        let kept = outside_root(
            "s3://lake/accounts/a/catalogs/c",
            vec![
                left("s3://lake/accounts/a/catalogs/c/s/t/"),
                left("s3://lake/metastore/c/s/t2/"),
            ],
        );
        assert_eq!(kept, vec![left("s3://lake/metastore/c/s/t2/")]);
        assert_eq!(outside_root("", vec![left("s3://x/y/")]).len(), 1);
        assert_eq!(as_prefix("s3://x/y"), "s3://x/y/");
    }
}
