//! UC wire shapes (OSS Unity Catalog v0.8.0 api/all.yaml, Apache-2.0) and
//! their mapping from domain types.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use lake_catalog::application::browse::Browsed;
use lake_catalog::domain::{Catalog, Metastore, Schema, Table};
use lake_kernel::domain::PrivilegeAssignment;

fn ms(t: chrono::DateTime<chrono::Utc>) -> i64 {
    t.timestamp_millis()
}

#[derive(Deserialize, Default)]
pub struct PageQuery {
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
    pub catalog_name: Option<String>,
    pub schema_name: Option<String>,
}

#[derive(Serialize)]
pub struct MetastoreSummary {
    pub metastore_id: String,
    pub name: String,
    /// Phase 5: the metastore admin (absent on a pre-phase-5 metastore).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub region: Option<String>,
}

impl From<Metastore> for MetastoreSummary {
    fn from(m: Metastore) -> Self {
        MetastoreSummary {
            metastore_id: m.id.to_string(),
            name: m.name,
            owner: None,
            region: None,
        }
    }
}

#[derive(Deserialize)]
pub struct CreateCatalog {
    pub name: String,
    pub comment: Option<String>,
    #[serde(default)]
    pub properties: BTreeMap<String, String>,
    pub storage_root: Option<String>,
    /// Federation (ADR-032): a foreign catalog over this connection.
    pub connection_name: Option<String>,
    /// Foreign catalogs only: `database`.
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub struct CatalogInfo {
    pub id: String,
    pub name: String,
    pub owner: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub storage_root: String,
    pub storage_location: String,
    pub isolation_mode: &'static str,
    pub browse_only: bool,
    /// SYSTEM_CATALOG for the read-only system catalog, FOREIGN_CATALOG
    /// for a mirror of a remote database, else MANAGED_CATALOG.
    pub catalog_type: &'static str,
    /// Foreign catalogs: the connection they mirror through (as Databricks'
    /// CatalogInfo; not yet in contracts/openapi.yaml CatalogInfo).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection_name: Option<String>,
    /// Foreign catalogs: `database`, the mirrored remote database.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<BTreeMap<String, String>>,
    pub created_at: i64,
    pub created_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<String>,
}

impl From<Catalog> for CatalogInfo {
    fn from(c: Catalog) -> Self {
        let catalog_type = if lake_catalog::domain::system::is_system_catalog(&c.name) {
            "SYSTEM_CATALOG"
        } else if c.foreign.is_some() {
            "FOREIGN_CATALOG"
        } else {
            "MANAGED_CATALOG"
        };
        let connection_name = c
            .foreign
            .as_ref()
            .and_then(|f| f.connection_name().map(String::from));
        let options = c.foreign.as_ref().map(|f| {
            BTreeMap::from([(
                lake_catalog::domain::foreign::DATABASE_OPTION.to_string(),
                f.database.clone(),
            )])
        });
        CatalogInfo {
            id: c.id.to_string(),
            name: c.name,
            owner: c.audit.owner,
            comment: c.comment,
            properties: c.properties,
            storage_location: c.storage_root.clone(),
            storage_root: c.storage_root,
            isolation_mode: c.isolation_mode.as_str(),
            browse_only: false,
            catalog_type,
            connection_name,
            options,
            created_at: ms(c.audit.created_at),
            created_by: c.audit.created_by,
            updated_at: c.audit.updated_at.map(ms),
            updated_by: c.audit.updated_by,
        }
    }
}

/// The read forms: browse_only as the application layer computed it for
/// the caller (lake_catalog::application::browse). A bare Catalog (create,
/// update) is its creator's or manager's: never browse-only.
impl From<Browsed<Catalog>> for CatalogInfo {
    fn from(b: Browsed<Catalog>) -> Self {
        CatalogInfo {
            browse_only: b.browse_only,
            ..b.item.into()
        }
    }
}

#[derive(Serialize)]
pub struct ListCatalogsResponse {
    pub catalogs: Vec<CatalogInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateSchema {
    pub name: String,
    pub catalog_name: String,
    pub comment: Option<String>,
    #[serde(default)]
    pub properties: BTreeMap<String, String>,
    pub storage_root: Option<String>,
}

#[derive(Serialize)]
pub struct SchemaInfo {
    pub schema_id: String,
    pub name: String,
    pub catalog_name: String,
    pub full_name: String,
    pub owner: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub browse_only: bool,
    pub created_at: i64,
    pub created_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<String>,
}

impl From<Schema> for SchemaInfo {
    fn from(s: Schema) -> Self {
        SchemaInfo {
            schema_id: s.id.to_string(),
            full_name: format!("{}.{}", s.catalog_name, s.name),
            name: s.name,
            catalog_name: s.catalog_name,
            owner: s.audit.owner,
            comment: s.comment,
            properties: s.properties,
            browse_only: false,
            created_at: ms(s.audit.created_at),
            created_by: s.audit.created_by,
            updated_at: s.audit.updated_at.map(ms),
            updated_by: s.audit.updated_by,
        }
    }
}

/// The read forms: browse_only as the application layer computed it for
/// the caller (lake_catalog::application::browse). A bare Schema (create,
/// update) is its creator's or manager's: never browse-only.
impl From<Browsed<Schema>> for SchemaInfo {
    fn from(b: Browsed<Schema>) -> Self {
        SchemaInfo {
            browse_only: b.browse_only,
            ..b.item.into()
        }
    }
}

#[derive(Serialize)]
pub struct ListSchemasResponse {
    pub schemas: Vec<SchemaInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Serialize)]
pub struct ColumnInfo {
    pub name: String,
    pub type_text: String,
    pub type_name: String,
    pub type_json: String,
    pub position: i32,
    pub nullable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// Iceberg type -> UC type_name (ColumnTypeName).
fn uc_type(t: &Value) -> (String, String) {
    match t {
        Value::String(s) => {
            let name = match s.as_str() {
                "boolean" => "BOOLEAN",
                "int" => "INT",
                "long" => "LONG",
                "float" => "FLOAT",
                "double" => "DOUBLE",
                "date" => "DATE",
                "timestamp" | "timestamp_ns" => "TIMESTAMP_NTZ",
                "timestamptz" | "timestamptz_ns" => "TIMESTAMP",
                "string" | "uuid" => "STRING",
                "binary" => "BINARY",
                "variant" => "VARIANT",
                s if s.starts_with("decimal") => "DECIMAL",
                s if s.starts_with("fixed") => "BINARY",
                _ => "USER_DEFINED_TYPE",
            };
            (name.to_string(), s.to_string())
        }
        Value::Object(o) => {
            let name = match o.get("type").and_then(Value::as_str) {
                Some("struct") => "STRUCT",
                Some("list") => "ARRAY",
                Some("map") => "MAP",
                _ => "USER_DEFINED_TYPE",
            };
            (name.to_string(), t.to_string())
        }
        _ => ("USER_DEFINED_TYPE".into(), t.to_string()),
    }
}

/// Columns of the current Iceberg schema.
fn columns(metadata: Option<&Value>) -> Vec<ColumnInfo> {
    let Some(m) = metadata else { return vec![] };
    let current = m
        .get("current-schema-id")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let schema = m.get("schemas").and_then(Value::as_array).and_then(|a| {
        a.iter()
            .find(|s| s.get("schema-id").and_then(Value::as_i64) == Some(current))
    });
    let Some(fields) = schema
        .and_then(|s| s.get("fields"))
        .and_then(Value::as_array)
    else {
        return vec![];
    };
    fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let (type_name, type_text) = uc_type(f.get("type").unwrap_or(&Value::Null));
            let name = f.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let nullable = !f.get("required").and_then(Value::as_bool).unwrap_or(false);
            ColumnInfo {
                type_json: json!({ "name": name, "type": f.get("type"), "nullable": nullable, "metadata": {} }).to_string(),
                name,
                type_text,
                type_name,
                position: i as i32,
                nullable,
                comment: f.get("doc").and_then(Value::as_str).map(String::from),
            }
        })
        .collect()
}

#[derive(Serialize)]
pub struct TableInfo {
    pub table_id: String,
    pub name: String,
    pub catalog_name: String,
    pub schema_name: String,
    pub table_type: String,
    pub data_source_format: String,
    pub columns: Vec<ColumnInfo>,
    pub storage_location: String,
    pub owner: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub browse_only: bool,
    pub created_at: i64,
    pub created_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<String>,
}

impl From<Table> for TableInfo {
    fn from(t: Table) -> Self {
        TableInfo {
            table_id: t.id.to_string(),
            columns: columns(t.metadata.as_ref()),
            name: t.name,
            catalog_name: t.catalog_name,
            schema_name: t.schema_name,
            table_type: t.table_type,
            data_source_format: t.data_source_format,
            storage_location: t.storage_location,
            owner: t.audit.owner,
            comment: t.comment,
            properties: t.properties,
            browse_only: false,
            created_at: ms(t.audit.created_at),
            created_by: t.audit.created_by,
            updated_at: t.audit.updated_at.map(ms),
            updated_by: t.audit.updated_by,
        }
    }
}

/// The read forms: browse_only as the application layer computed it for
/// the caller (lake_catalog::application::browse). A bare Table (create,
/// update) is its creator's or manager's: never browse-only.
impl From<Browsed<Table>> for TableInfo {
    fn from(b: Browsed<Table>) -> Self {
        TableInfo {
            browse_only: b.browse_only,
            ..b.item.into()
        }
    }
}

#[derive(Serialize)]
pub struct ListTablesResponse {
    pub tables: Vec<TableInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Serialize)]
pub struct PermissionsList {
    pub privilege_assignments: Vec<PrivilegeAssignmentDto>,
}

#[derive(Serialize)]
pub struct PrivilegeAssignmentDto {
    pub principal: String,
    pub privileges: Vec<String>,
}

impl From<Vec<PrivilegeAssignment>> for PermissionsList {
    fn from(v: Vec<PrivilegeAssignment>) -> Self {
        PermissionsList {
            privilege_assignments: v
                .into_iter()
                .map(|a| PrivilegeAssignmentDto {
                    principal: a.principal,
                    privileges: a.privileges,
                })
                .collect(),
        }
    }
}

#[derive(Deserialize)]
pub struct PermissionsChangeDto {
    pub principal: String,
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
}

#[derive(Deserialize)]
pub struct UpdatePermissions {
    pub changes: Vec<PermissionsChangeDto>,
}

impl UpdatePermissions {
    pub fn into_changes(self) -> Vec<lake_catalog::application::permissions::RawChange> {
        self.changes
            .into_iter()
            .map(|c| lake_catalog::application::permissions::RawChange {
                principal: c.principal,
                add: c.add,
                remove: c.remove,
            })
            .collect()
    }
}

#[derive(Deserialize)]
pub struct PermissionsQuery {
    pub principal: Option<String>,
}

#[derive(Deserialize)]
pub struct GenerateTemporaryTableCredential {
    pub table_id: String,
    pub operation: String,
}
