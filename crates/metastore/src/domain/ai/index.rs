//! Vector indexes and feature tables (business-spec ai.vector_search and
//! ai.feature_tables). Both are catalog tables: a vector index is a lake
//! table the `vector_sync` job fills - the source's primary key, the
//! embedded text and the embedding (a JSON array of numbers, so every
//! engine reads it) - and a feature table is a lake table with key columns.
//! The Iceberg schemas of both are built here as JSON (the Iceberg spec's
//! form), so the application hands the catalog a plain schema.

use serde_json::{Value, json};

use lake_kernel::domain::DomainError;

/// The index table's embedding column.
pub const EMBEDDING_COLUMN: &str = "embedding";
/// Most key columns a feature table may have.
pub const MAX_KEYS: usize = 8;
/// Most columns a feature table may have.
pub const MAX_COLUMNS: usize = 500;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// How an index follows its source (openapi CreateVectorIndex.sync).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncMode {
    /// Synced on syncVectorIndex.
    Triggered,
    /// Synced whenever the source has a new snapshot.
    Continuous,
}

impl SyncMode {
    pub fn parse(raw: Option<&str>) -> Result<Self, DomainError> {
        match raw.unwrap_or("triggered") {
            "triggered" => Ok(SyncMode::Triggered),
            "continuous" => Ok(SyncMode::Continuous),
            other => Err(invalid(format!(
                "sync is triggered or continuous, not {other}"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SyncMode::Triggered => "triggered",
            SyncMode::Continuous => "continuous",
        }
    }
}

/// openapi VectorIndex.status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexStatus {
    Provisioning,
    Online,
    Syncing,
    Failed,
}

impl IndexStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            IndexStatus::Provisioning => "PROVISIONING",
            IndexStatus::Online => "ONLINE",
            IndexStatus::Syncing => "SYNCING",
            IndexStatus::Failed => "FAILED",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        [
            IndexStatus::Provisioning,
            IndexStatus::Online,
            IndexStatus::Syncing,
            IndexStatus::Failed,
        ]
        .into_iter()
        .find(|s| s.as_str() == raw)
        .ok_or_else(|| invalid(format!("unknown index status {raw}")))
    }

    /// A queued sync whose job ended without success leaves the index FAILED.
    pub fn with_job(self, job_failed: bool) -> Self {
        match self {
            IndexStatus::Provisioning | IndexStatus::Syncing if job_failed => IndexStatus::Failed,
            other => other,
        }
    }
}

/// How the index gets its vectors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbeddingSource {
    /// Text embedded by a serving endpoint the creator can query.
    Endpoint(String),
    /// The source column already holds vectors of this dimension.
    Vectors(u32),
}

impl EmbeddingSource {
    /// From the request: an endpoint, or a dimension for a vector column.
    pub fn parse(endpoint: Option<&str>, dimension: Option<i64>) -> Result<Self, DomainError> {
        match (endpoint.filter(|e| !e.trim().is_empty()), dimension) {
            (Some(e), _) => Ok(EmbeddingSource::Endpoint(e.to_string())),
            (None, Some(d)) if (1..=8192).contains(&d) => {
                Ok(EmbeddingSource::Vectors(u32::try_from(d).unwrap_or(1)))
            }
            (None, Some(_)) => Err(invalid("embedding_dimension is between 1 and 8192")),
            (None, None) => Err(invalid(
                "name an embedding_endpoint, or an embedding_dimension for a vector column",
            )),
        }
    }
}

/// Iceberg type names of the source column kinds an index accepts.
fn is_text(iceberg_type: &Value) -> bool {
    iceberg_type.as_str() == Some("string")
}

fn is_vector(iceberg_type: &Value) -> bool {
    let element = iceberg_type.get("element").and_then(Value::as_str);
    iceberg_type.get("type").and_then(Value::as_str) == Some("list")
        && matches!(element, Some("double" | "float"))
}

/// The fields of an Iceberg table's current schema, from its metadata.
pub fn current_fields(metadata: &Value) -> Vec<(String, Value)> {
    let current = metadata.get("current-schema-id").and_then(Value::as_i64);
    let schemas = metadata
        .get("schemas")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let schema = schemas
        .iter()
        .find(|s| s.get("schema-id").and_then(Value::as_i64) == current)
        .or_else(|| schemas.last());
    let Some(fields) = schema
        .and_then(|s| s.get("fields"))
        .and_then(Value::as_array)
    else {
        return vec![];
    };
    fields
        .iter()
        .filter_map(|f| Some((f.get("name")?.as_str()?.to_string(), f.get("type")?.clone())))
        .collect()
}

/// The source columns an index reads must exist with fitting types: any
/// primitive key, and a text column for an endpoint or a vector column.
pub fn check_source(
    fields: &[(String, Value)],
    primary_key: &str,
    source_column: &str,
    embedding: &EmbeddingSource,
) -> Result<(), DomainError> {
    let find = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, t)| t);
    let key = find(primary_key)
        .ok_or_else(|| invalid(format!("the source has no column {primary_key}")))?;
    if !key.is_string() {
        return Err(invalid(format!(
            "primary key {primary_key} must be a primitive column"
        )));
    }
    let source = find(source_column)
        .ok_or_else(|| invalid(format!("the source has no column {source_column}")))?;
    let fits = match embedding {
        EmbeddingSource::Endpoint(_) => is_text(source),
        EmbeddingSource::Vectors(_) => is_vector(source),
    };
    if !fits {
        return Err(invalid(format!(
            "column {source_column} must be text to embed, or a list of numbers with embedding_dimension"
        )));
    }
    if primary_key == source_column {
        return Err(invalid("the primary key and the embedded column differ"));
    }
    Ok(())
}

fn field(id: i64, name: &str, kind: Value, required: bool) -> Value {
    json!({"id": id, "name": name, "required": required, "type": kind})
}

/// The index table's schema: the key, the embedded text (kept for answers;
/// left out for vector sources) and the embedding as JSON text.
pub fn index_schema(primary_key: &str, text_column: Option<&str>) -> Value {
    let mut fields = vec![field(1, primary_key, json!("string"), false)];
    if let Some(text) = text_column {
        fields.push(field(2, text, json!("string"), false));
    }
    fields.push(field(3, EMBEDDING_COLUMN, json!("string"), false));
    json!({"type": "struct", "schema-id": 0, "fields": fields})
}

/// The Iceberg primitive of a feature-table column type as written
/// (SQL or Iceberg spelling).
pub fn iceberg_type(raw: &str) -> Result<&'static str, DomainError> {
    let t = raw.trim().to_ascii_lowercase();
    Ok(match t.as_str() {
        "string" | "varchar" | "text" => "string",
        "long" | "bigint" | "int64" => "long",
        "int" | "integer" | "int32" => "int",
        "double" | "float64" => "double",
        "float" | "real" | "float32" => "float",
        "boolean" | "bool" => "boolean",
        "date" => "date",
        "timestamp" | "timestamptz" => "timestamptz",
        _ => return Err(invalid(format!("unsupported column type {raw}"))),
    })
}

/// A feature table's columns as asked (name, type).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureColumn {
    pub name: String,
    pub column_type: String,
}

/// Validate keys against columns and build the Iceberg schema; key
/// columns are required.
pub fn feature_schema(
    columns: &[FeatureColumn],
    primary_keys: &[String],
    timestamp_key: Option<&str>,
) -> Result<Value, DomainError> {
    if columns.is_empty() || columns.len() > MAX_COLUMNS {
        return Err(invalid(format!(
            "a feature table has 1 to {MAX_COLUMNS} columns"
        )));
    }
    if primary_keys.is_empty() || primary_keys.len() > MAX_KEYS {
        return Err(invalid(format!(
            "a feature table has 1 to {MAX_KEYS} primary keys"
        )));
    }
    let mut names = std::collections::BTreeSet::new();
    let mut fields = Vec::with_capacity(columns.len());
    for (i, c) in columns.iter().enumerate() {
        if c.name.trim().is_empty() || !names.insert(c.name.as_str()) {
            return Err(invalid(format!(
                "column {:?} is empty or listed twice",
                c.name
            )));
        }
        let required = primary_keys.contains(&c.name) || timestamp_key == Some(c.name.as_str());
        let id = i64::try_from(i).unwrap_or(0) + 1;
        fields.push(field(
            id,
            &c.name,
            json!(iceberg_type(&c.column_type)?),
            required,
        ));
    }
    for key in primary_keys.iter().map(String::as_str).chain(timestamp_key) {
        if !names.contains(key) {
            return Err(invalid(format!("key {key} is not a column")));
        }
    }
    if let Some(ts) = timestamp_key
        && primary_keys.iter().any(|k| k == ts)
    {
        return Err(invalid("the timestamp key is not also a primary key"));
    }
    Ok(json!({"type": "struct", "schema-id": 0, "fields": fields}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata() -> Value {
        json!({"current-schema-id": 1, "schemas": [
            {"schema-id": 0, "fields": []},
            {"schema-id": 1, "fields": [
                {"id": 1, "name": "id", "type": "long"},
                {"id": 2, "name": "body", "type": "string"},
                {"id": 3, "name": "vec", "type": {"type": "list", "element-id": 4, "element": "double", "element-required": false}}
            ]}
        ]})
    }

    #[test]
    fn checks_source_columns_against_the_current_schema() {
        let fields = current_fields(&metadata());
        assert_eq!(fields.len(), 3);
        let text = EmbeddingSource::Endpoint("e".into());
        assert!(check_source(&fields, "id", "body", &text).is_ok());
        assert!(check_source(&fields, "id", "vec", &text).is_err());
        assert!(check_source(&fields, "id", "vec", &EmbeddingSource::Vectors(3)).is_ok());
        assert!(check_source(&fields, "nope", "body", &text).is_err());
        assert!(check_source(&fields, "vec", "body", &text).is_err());
        assert!(check_source(&fields, "body", "body", &text).is_err());
    }

    #[test]
    fn index_and_feature_schemas_are_iceberg_structs() {
        let s = index_schema("id", Some("body"));
        let names: Vec<&str> = s["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["id", "body", EMBEDDING_COLUMN]);
        let cols = vec![
            FeatureColumn {
                name: "user_id".into(),
                column_type: "BIGINT".into(),
            },
            FeatureColumn {
                name: "ts".into(),
                column_type: "timestamp".into(),
            },
            FeatureColumn {
                name: "score".into(),
                column_type: "double".into(),
            },
        ];
        let f = feature_schema(&cols, &["user_id".into()], Some("ts")).unwrap();
        assert_eq!(f["fields"][0]["type"], "long");
        assert_eq!(f["fields"][0]["required"], true);
        assert_eq!(f["fields"][2]["required"], false);
        assert!(feature_schema(&cols, &["missing".into()], None).is_err());
        assert!(feature_schema(&cols, &["ts".into()], Some("ts")).is_err());
        assert!(feature_schema(&cols, &[], None).is_err());
        assert!(iceberg_type("geometry").is_err());
    }

    #[test]
    fn statuses_and_sources_parse() {
        assert_eq!(IndexStatus::Syncing.with_job(true), IndexStatus::Failed);
        assert_eq!(IndexStatus::Online.with_job(true), IndexStatus::Online);
        assert_eq!(IndexStatus::parse("ONLINE").unwrap(), IndexStatus::Online);
        assert!(EmbeddingSource::parse(None, None).is_err());
        assert_eq!(
            EmbeddingSource::parse(None, Some(3)).unwrap(),
            EmbeddingSource::Vectors(3)
        );
        assert!(SyncMode::parse(Some("hourly")).is_err());
    }
}
