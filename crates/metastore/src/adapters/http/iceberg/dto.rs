//! Iceberg REST wire shapes (Apache Iceberg REST catalog spec).

use std::collections::{BTreeMap, HashMap};

use iceberg::spec::{Schema as IcebergSchema, SortOrder, TableMetadata, UnboundPartitionSpec};
use iceberg::{TableRequirement, TableUpdate};
use serde::{Deserialize, Serialize};

use lake_catalog::application::iceberg::{CreateTable, LoadedTable};
use lake_catalog::ports::VendedCredential;

#[derive(Deserialize, Default)]
pub struct IcebergQuery {
    #[serde(rename = "pageToken")]
    pub page_token: Option<String>,
    #[serde(rename = "pageSize")]
    pub page_size: Option<i64>,
    pub parent: Option<String>,
    pub warehouse: Option<String>,
}

#[derive(Serialize)]
pub struct ConfigResponse {
    pub defaults: BTreeMap<String, String>,
    pub overrides: BTreeMap<String, String>,
    pub endpoints: Vec<&'static str>,
}

pub const ENDPOINTS: &[&str] = &[
    "GET /v1/{prefix}/namespaces",
    "POST /v1/{prefix}/namespaces",
    "GET /v1/{prefix}/namespaces/{namespace}",
    "HEAD /v1/{prefix}/namespaces/{namespace}",
    "GET /v1/{prefix}/namespaces/{namespace}/tables",
    "POST /v1/{prefix}/namespaces/{namespace}/tables",
    "GET /v1/{prefix}/namespaces/{namespace}/tables/{table}",
    "HEAD /v1/{prefix}/namespaces/{namespace}/tables/{table}",
    "POST /v1/{prefix}/namespaces/{namespace}/tables/{table}",
    "DELETE /v1/{prefix}/namespaces/{namespace}/tables/{table}",
    "POST /v1/{prefix}/transactions/commit",
];

#[derive(Serialize)]
pub struct ListNamespacesResponse {
    pub namespaces: Vec<Vec<String>>,
    #[serde(rename = "next-page-token", skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateNamespaceRequest {
    pub namespace: Vec<String>,
    #[serde(default)]
    pub properties: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub struct NamespaceResponse {
    pub namespace: Vec<String>,
    pub properties: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
pub struct TableIdentifier {
    pub namespace: Vec<String>,
    pub name: String,
}

#[derive(Serialize)]
pub struct ListTablesResponse {
    pub identifiers: Vec<TableIdentifier>,
    #[serde(rename = "next-page-token", skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct CreateTableRequest {
    pub name: String,
    pub location: Option<String>,
    pub schema: IcebergSchema,
    pub partition_spec: Option<UnboundPartitionSpec>,
    pub write_order: Option<SortOrder>,
    #[serde(default)]
    pub stage_create: bool,
    #[serde(default)]
    pub properties: HashMap<String, String>,
}

impl From<CreateTableRequest> for CreateTable {
    fn from(r: CreateTableRequest) -> Self {
        CreateTable {
            name: r.name,
            location: r.location,
            schema: r.schema,
            partition_spec: r.partition_spec,
            write_order: r.write_order,
            stage_create: r.stage_create,
            properties: r.properties.into_iter().collect(),
        }
    }
}

#[derive(Serialize)]
pub struct StorageCredential {
    pub prefix: String,
    pub config: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub struct LoadTableResult {
    #[serde(rename = "metadata-location", skip_serializing_if = "Option::is_none")]
    pub metadata_location: Option<String>,
    pub metadata: TableMetadata,
    pub config: BTreeMap<String, String>,
    #[serde(rename = "storage-credentials", skip_serializing_if = "Vec::is_empty")]
    pub storage_credentials: Vec<StorageCredential>,
}

/// Iceberg config key of a hybrid signed grant (contracts/agent.proto StorageGrant).
pub const STORAGE_GRANT_KEY: &str = "noddle.storage-grant";

/// Client configuration for vended credentials: endpoint, path-style and
/// region travel with the keys (R-02). A hybrid grant carries no key at all.
fn credential_config(credential: &VendedCredential) -> BTreeMap<String, String> {
    let c = match credential {
        VendedCredential::Keys(c) => c,
        VendedCredential::Grant(g) => {
            return BTreeMap::from([(STORAGE_GRANT_KEY.to_string(), g.token.clone())]);
        }
    };
    BTreeMap::from([
        ("s3.endpoint".to_string(), c.endpoint.clone()),
        ("s3.path-style-access".to_string(), c.path_style.to_string()),
        ("s3.region".to_string(), c.region.clone()),
        ("client.region".to_string(), c.region.clone()),
        ("s3.access-key-id".to_string(), c.access_key_id.clone()),
        (
            "s3.secret-access-key".to_string(),
            c.secret_access_key.clone(),
        ),
        ("s3.session-token".to_string(), c.session_token.clone()),
        (
            "s3.session-token-expires-at-ms".to_string(),
            c.expires_at.timestamp_millis().to_string(),
        ),
    ])
}

impl From<LoadedTable> for LoadTableResult {
    fn from(t: LoadedTable) -> Self {
        let (config, storage_credentials) = match &t.credential {
            Some(c) => {
                let cfg = credential_config(c);
                let prefix = format!("{}/", t.location.trim_end_matches('/'));
                (
                    cfg.clone(),
                    vec![StorageCredential {
                        prefix,
                        config: cfg,
                    }],
                )
            }
            None => (BTreeMap::new(), vec![]),
        };
        LoadTableResult {
            metadata_location: t.metadata_location,
            metadata: t.metadata,
            config,
            storage_credentials,
        }
    }
}

#[derive(Deserialize)]
pub struct CommitTableRequest {
    #[serde(default)]
    pub identifier: Option<TableIdentifier>,
    #[serde(default)]
    pub requirements: Vec<TableRequirement>,
    #[serde(default)]
    pub updates: Vec<TableUpdate>,
}

#[derive(Serialize)]
pub struct CommitTableResponse {
    #[serde(rename = "metadata-location")]
    pub metadata_location: String,
    pub metadata: TableMetadata,
}

#[derive(Deserialize)]
pub struct CommitTransactionRequest {
    #[serde(rename = "table-changes")]
    pub table_changes: Vec<CommitTableRequest>,
}
