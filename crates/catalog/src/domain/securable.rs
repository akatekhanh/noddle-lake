//! Securables (business-spec securables) and the entities phase 1 stores.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use lake_kernel::domain::{AuthzKind, DomainError};

use super::binding::IsolationMode;
use super::descriptor::descriptor;

/// Every business-spec securable type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SecurableKind {
    Metastore,
    Catalog,
    Schema,
    Table,
    View,
    Volume,
    Function,
    RegisteredModel,
    StorageCredential,
    ExternalLocation,
    Connection,
    ServiceCredential,
}

impl SecurableKind {
    /// Every type, in business-spec order.
    pub const ALL: [SecurableKind; 12] = [
        SecurableKind::Metastore,
        SecurableKind::Catalog,
        SecurableKind::Schema,
        SecurableKind::Table,
        SecurableKind::View,
        SecurableKind::Volume,
        SecurableKind::Function,
        SecurableKind::RegisteredModel,
        SecurableKind::StorageCredential,
        SecurableKind::ExternalLocation,
        SecurableKind::Connection,
        SecurableKind::ServiceCredential,
    ];

    /// The business-spec type name.
    pub fn as_str(self) -> &'static str {
        match self {
            SecurableKind::Metastore => "metastore",
            SecurableKind::Catalog => "catalog",
            SecurableKind::Schema => "schema",
            SecurableKind::Table => "table",
            SecurableKind::View => "view",
            SecurableKind::Volume => "volume",
            SecurableKind::Function => "function",
            SecurableKind::RegisteredModel => "registered_model",
            SecurableKind::StorageCredential => "storage_credential",
            SecurableKind::ExternalLocation => "external_location",
            SecurableKind::Connection => "connection",
            SecurableKind::ServiceCredential => "service_credential",
        }
    }

    /// Parses business-spec names and the UC spellings (`credential`).
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let lower = raw.to_ascii_lowercase();
        if lower == "credential" {
            return Ok(SecurableKind::StorageCredential);
        }
        // The UC spellings of the phase-9 types.
        match lower.as_str() {
            "model" => return Ok(SecurableKind::RegisteredModel),
            "service-credential" => return Ok(SecurableKind::ServiceCredential),
            _ => {}
        }
        SecurableKind::ALL
            .into_iter()
            .find(|k| k.as_str() == lower)
            .ok_or_else(|| DomainError::UnknownSecurable(raw.to_string()))
    }

    /// The object type used for relation tuples, for the kinds served so far
    /// (the type's descriptor).
    pub fn authz_kind(self) -> Option<AuthzKind> {
        descriptor(self).authz_type
    }
}

/// Audit fields every securable carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Audit {
    pub owner: String,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
    pub updated_at: Option<DateTime<Utc>>,
    pub updated_by: Option<String>,
}

impl Audit {
    pub fn new(owner: &str, now: DateTime<Utc>) -> Self {
        Audit {
            owner: owner.to_string(),
            created_at: now,
            created_by: owner.to_string(),
            updated_at: None,
            updated_by: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metastore {
    pub id: Uuid,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Catalog {
    pub id: Uuid,
    pub metastore_id: Uuid,
    pub name: String,
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub storage_root: String,
    pub isolation_mode: IsolationMode,
    /// The owner tuple's subject (`user:<id>` or `group:<id>#member`), so
    /// a transfer deletes exactly that tuple and the owner is compared by
    /// subject (migration 0007). None only before the startup backfill.
    pub owner_subject: Option<String>,
    /// A foreign catalog's connection and remote database (ADR-032); None
    /// for managed and system catalogs.
    pub foreign: Option<super::foreign::ForeignSource>,
    pub audit: Audit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Schema {
    pub id: Uuid,
    pub catalog_id: Uuid,
    pub catalog_name: String,
    pub name: String,
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub audit: Audit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableState {
    /// An Iceberg stage-create whose first commit has not landed; invisible to reads.
    Staged,
    Active,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub id: Uuid,
    pub schema_id: Uuid,
    pub catalog_id: Uuid,
    pub catalog_name: String,
    pub schema_name: String,
    pub name: String,
    pub table_type: String,
    pub data_source_format: String,
    pub storage_location: String,
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub state: TableState,
    /// Pointer to the current Iceberg metadata file; None while staged.
    pub metadata_location: Option<String>,
    /// Copy of the current Iceberg table metadata.
    pub metadata: Option<Value>,
    /// Optimistic-concurrency version of the pointer.
    pub version: i64,
    pub audit: Audit,
}

impl Table {
    pub fn full_name(&self) -> String {
        format!("{}.{}.{}", self.catalog_name, self.schema_name, self.name)
    }
}

/// Managed storage layout (ADR-038 default, DB6). A catalog created now
/// gets the root `s3://<bucket>/accounts/<account_id>/catalogs/<catalog_id>/`;
/// one created before keeps `s3://<bucket>/metastore/<catalog_id>/`. The
/// root is stored on the catalog row, and everything managed under a
/// catalog (tables `<root><schema_id>/<table_id>`, volumes, models) is
/// placed under the root the catalog was stored with, so old catalogs keep
/// loading and writing where they always did. STS session policies are
/// built from each location and do not change; the STS parent stays one
/// for the whole bucket until per-account IAM is automated.
#[derive(Clone, Debug)]
pub struct StorageLayout {
    pub bucket: String,
}

impl StorageLayout {
    /// `s3://<bucket>/accounts/<account_id>/`: everything managed for one account.
    pub fn account_root(&self, account: Uuid) -> String {
        format!("s3://{}/accounts/{account}/", self.bucket)
    }

    /// The root of a catalog created now.
    pub fn catalog_root(&self, account: Uuid, catalog: Uuid) -> String {
        format!("{}catalogs/{catalog}/", self.account_root(account))
    }

    /// The root catalogs were created with before ADR-038.
    pub fn legacy_catalog_root(&self, catalog: Uuid) -> String {
        format!("s3://{}/metastore/{catalog}/", self.bucket)
    }

    /// The root a catalog's managed children go under: its stored root,
    /// else (a row without one) the legacy root.
    pub fn root_of(&self, c: &Catalog) -> String {
        if c.storage_root.trim().is_empty() {
            return self.legacy_catalog_root(c.id);
        }
        let mut root = c.storage_root.trim_end_matches('/').to_string();
        root.push('/');
        root
    }

    /// Table location without a trailing slash, as Iceberg expects.
    pub fn table_location(&self, c: &Catalog, schema: Uuid, table: Uuid) -> String {
        format!("{}{schema}/{table}", self.root_of(c))
    }

    /// The prefixes of managed storage no external location may overlap:
    /// the legacy one and the per-account one.
    pub fn managed_roots(&self) -> [String; 2] {
        [
            format!("s3://{}/metastore/", self.bucket),
            format!("s3://{}/accounts/", self.bucket),
        ]
    }
}

/// Split `s3://bucket/key/prefix` into (bucket, key prefix ending in '/').
pub fn split_s3_url(url: &str) -> Result<(String, String), DomainError> {
    let rest = url
        .strip_prefix("s3://")
        .or_else(|| url.strip_prefix("s3a://"))
        .ok_or_else(|| DomainError::Invalid(format!("not an s3 location: {url}")))?;
    let (bucket, key) = rest.split_once('/').unwrap_or((rest, ""));
    if bucket.is_empty() {
        return Err(DomainError::Invalid(format!("no bucket in {url}")));
    }
    let mut prefix = key.trim_end_matches('/').to_string();
    if !prefix.is_empty() {
        prefix.push('/');
    }
    Ok((bucket.to_string(), prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn securable_kinds_round_trip() {
        for k in SecurableKind::ALL {
            assert_eq!(SecurableKind::parse(k.as_str()).unwrap(), k);
        }
        assert_eq!(
            SecurableKind::parse("credential").unwrap(),
            SecurableKind::StorageCredential
        );
        assert!(SecurableKind::parse("share").is_err());
    }

    #[test]
    fn layout_and_split() {
        let l = StorageLayout {
            bucket: "lake".into(),
        };
        let (a, c, s, t) = (
            Uuid::from_u128(1),
            Uuid::from_u128(2),
            Uuid::nil(),
            Uuid::nil(),
        );
        let root = l.catalog_root(a, c);
        assert_eq!(root, format!("s3://lake/accounts/{a}/catalogs/{c}/"));
        let catalog = |storage_root: &str| Catalog {
            id: c,
            metastore_id: Uuid::nil(),
            name: "c".into(),
            comment: None,
            properties: BTreeMap::new(),
            storage_root: storage_root.into(),
            isolation_mode: IsolationMode::Open,
            owner_subject: None,
            foreign: None,
            audit: Audit::new("o", chrono::Utc::now()),
        };
        let loc = l.table_location(&catalog(&root), s, t);
        let (bucket, prefix) = split_s3_url(&loc).unwrap();
        assert_eq!(bucket, "lake");
        assert_eq!(prefix, format!("accounts/{a}/catalogs/{c}/{s}/{t}/"));
        // A catalog created before ADR-038 keeps its root.
        let old = catalog(&l.legacy_catalog_root(c));
        assert_eq!(
            l.table_location(&old, s, t),
            format!("s3://lake/metastore/{c}/{s}/{t}")
        );
        let unrooted = catalog("");
        assert_eq!(l.root_of(&unrooted), l.legacy_catalog_root(c));
        assert_eq!(l.root_of(&catalog("s3://lake/x")), "s3://lake/x/");
    }
}
