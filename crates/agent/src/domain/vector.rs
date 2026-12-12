//! A vector_sync job (business-spec ai.vector_search): rebuild an index
//! table from its source table at a pinned snapshot (agent.proto
//! VectorSyncSpec, JobSpec.vector_sync). Pure: checks the spec and renders
//! the index table's statements.

use super::csv::{CsvRow, VectorError, embedding_json, vector_literal};
use super::feed::{LakeTable, ident, literal};
use serde::Deserialize;

/// The index table's embedding column (JSON array of numbers as text).
pub const EMBEDDING_COLUMN: &str = "embedding";
/// Rows per INSERT statement (embeddings make rows large).
pub const INSERT_BATCH: usize = 100;
/// Texts per embeddings call to the AI gateway.
pub const EMBED_BATCH: usize = 64;
/// Brute-force search reads whole indexes: larger sources are refused.
pub const MAX_INDEX_ROWS: u64 = 100_000;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VectorSyncError {
    #[error("vector_sync spec is not valid JSON")]
    BadSpec,
    #[error("vector_sync spec: {0}")]
    Invalid(&'static str),
    #[error("vector_sync: the source has no column {0}")]
    MissingColumn(String),
    #[error("vector_sync: the source has {0} rows; an index holds at most {MAX_INDEX_ROWS}")]
    TooLarge(u64),
    #[error("vector_sync: {0}")]
    Vector(#[from] VectorError),
}

/// The data token the AI gateway checks embedding calls with; never printed.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct DataToken(String);

impl DataToken {
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for DataToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataToken(<redacted>)")
    }
}

/// The spec as the control plane sends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct VectorSync {
    pub index_id: String,
    pub source_catalog: String,
    /// `catalog.schema.table`
    pub source_table: String,
    pub snapshot_id: i64,
    pub primary_key: String,
    pub source_column: String,
    pub index_catalog: String,
    /// `catalog.schema.table`
    pub index_table: String,
    pub embedding_endpoint: Option<String>,
    pub embedding_dimension: Option<u32>,
    pub data_token: Option<DataToken>,
}

/// How rows get their embedding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Embedding<'a> {
    /// Embed the text column through this serving endpoint.
    Endpoint(&'a str, &'a DataToken),
    /// The source column already holds vectors of this dimension.
    Vectors(usize),
}

impl VectorSync {
    /// Parse and check a spec written as JSON (tests and tools).
    pub fn parse(json: &str) -> Result<Self, VectorSyncError> {
        let spec: VectorSync = serde_json::from_str(json).map_err(|_| VectorSyncError::BadSpec)?;
        spec.validated()
    }

    /// Check a spec received in JobSpec.vector_sync.
    pub fn validated(self) -> Result<Self, VectorSyncError> {
        self.check()?;
        Ok(self)
    }

    fn check(&self) -> Result<(), VectorSyncError> {
        let invalid = |why| Err(VectorSyncError::Invalid(why));
        if self.primary_key.is_empty() || self.source_column.is_empty() {
            return invalid("the key and source columns are named");
        }
        if self.primary_key == self.source_column || self.primary_key == EMBEDDING_COLUMN {
            return invalid("the key column differs from the other index columns");
        }
        let source_ok = self
            .source_table
            .split_once('.')
            .is_some_and(|(c, rest)| c == self.source_catalog && rest.contains('.'));
        if !source_ok {
            return invalid("the source table is not in the source catalog");
        }
        self.index()?;
        self.embedding()?;
        Ok(())
    }

    /// The index table inside the index catalog.
    pub fn index(&self) -> Result<LakeTable, VectorSyncError> {
        LakeTable::parse(&self.index_table, &self.index_catalog)
            .map_err(|_| VectorSyncError::Invalid("the index table is not in the index catalog"))
    }

    pub fn embedding(&self) -> Result<Embedding<'_>, VectorSyncError> {
        match (
            self.embedding_endpoint.as_deref().filter(|e| !e.is_empty()),
            self.embedding_dimension,
            self.data_token.as_ref(),
        ) {
            (Some(e), None, Some(t)) => Ok(Embedding::Endpoint(e, t)),
            (None, Some(d), _) if (1..=8192).contains(&d) => {
                Ok(Embedding::Vectors(usize::try_from(d).unwrap_or(0)))
            }
            _ => Err(VectorSyncError::Invalid(
                "an index embeds through an endpoint (with a data token) or reads vectors",
            )),
        }
    }

    /// The text column kept in the index (endpoint indexes only).
    pub fn text_column(&self) -> Option<&str> {
        self.embedding_endpoint
            .as_deref()
            .filter(|e| !e.is_empty())
            .map(|_| self.source_column.as_str())
    }
}

/// One index row: key, the embedded text when kept, the embedding JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexRow {
    pub key: String,
    pub text: Option<String>,
    pub embedding: String,
}

/// What a source export holds for the index: (key, value) per row whose
/// key and value are both set, and how many rows were skipped.
pub fn pick(rows: Vec<CsvRow>, key: usize, value: usize) -> (Vec<(String, String)>, u64) {
    let mut out = Vec::with_capacity(rows.len());
    let mut skipped = 0;
    for mut row in rows {
        let k = row.get_mut(key).and_then(Option::take);
        let v = row.get_mut(value).and_then(Option::take);
        match (k, v) {
            (Some(k), Some(v)) => out.push((k, v)),
            _ => skipped += 1,
        }
    }
    (out, skipped)
}

/// Rows whose source column holds vectors: the list literal becomes JSON.
pub fn vector_rows(
    picked: Vec<(String, String)>,
    dimension: usize,
) -> Result<Vec<IndexRow>, VectorSyncError> {
    picked
        .into_iter()
        .map(|(key, cell)| {
            Ok(IndexRow {
                key,
                text: None,
                embedding: vector_literal(&cell, dimension)?,
            })
        })
        .collect()
}

/// Rows of an endpoint index: each text with the embedding it got back.
pub fn embedded_rows(
    picked: Vec<(String, String)>,
    vectors: Vec<Vec<f64>>,
) -> Result<Vec<IndexRow>, VectorSyncError> {
    if picked.len() != vectors.len() {
        return Err(VectorSyncError::Invalid("one embedding per text"));
    }
    let dimension = vectors.first().map_or(0, Vec::len);
    picked
        .into_iter()
        .zip(vectors)
        .map(|((key, text), v)| {
            Ok(IndexRow {
                key,
                text: Some(text),
                embedding: embedding_json(&v, dimension)?,
            })
        })
        .collect()
}

/// One transaction: empty the index table, then insert every row.
pub fn write_statements(
    alias: &str,
    index: &LakeTable,
    (key, text): (&str, Option<&str>),
    rows: &[IndexRow],
) -> Vec<String> {
    let table = format!(
        "{}.{}.{}",
        ident(alias),
        ident(&index.schema),
        ident(&index.table)
    );
    let mut columns = vec![ident(key)];
    columns.extend(text.map(ident));
    columns.push(ident(EMBEDDING_COLUMN));
    let mut statements = vec![format!("DELETE FROM {table}")];
    for batch in rows.chunks(INSERT_BATCH) {
        let values: Vec<String> = batch
            .iter()
            .map(|r| {
                let mut cells = vec![literal(&r.key)];
                if text.is_some() {
                    cells.push(r.text.as_deref().map_or_else(|| "NULL".into(), literal));
                }
                cells.push(literal(&r.embedding));
                format!("({})", cells.join(", "))
            })
            .collect();
        statements.push(format!(
            "INSERT INTO {table} ({}) VALUES {}",
            columns.join(", "),
            values.join(", ")
        ));
    }
    statements
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec_json(extra: serde_json::Value) -> String {
        let mut base = json!({
            "index_id": "i1", "source_catalog": "sales", "source_table": "sales.s1.docs",
            "snapshot_id": 7, "primary_key": "id", "source_column": "body",
            "index_catalog": "ml", "index_table": "ml.s1.docs_idx",
            "embedding_endpoint": null, "embedding_dimension": null, "data_token": null,
        });
        for (k, v) in extra.as_object().unwrap() {
            base[k] = v.clone();
        }
        base.to_string()
    }

    #[test]
    fn specs_parse_and_check() {
        let s = VectorSync::parse(&spec_json(
            json!({"embedding_endpoint": "embed", "data_token": "tok-secret"}),
        ))
        .unwrap();
        assert!(matches!(
            s.embedding().unwrap(),
            Embedding::Endpoint("embed", _)
        ));
        assert_eq!(s.text_column(), Some("body"));
        assert!(!format!("{s:?}").contains("tok-secret"));
        let s = VectorSync::parse(&spec_json(json!({"embedding_dimension": 3}))).unwrap();
        assert_eq!(s.embedding().unwrap(), Embedding::Vectors(3));
        assert_eq!(s.text_column(), None);
        for bad in [
            json!({}),
            json!({"embedding_endpoint": "embed"}),
            json!({"embedding_dimension": 3, "source_table": "other.s1.docs"}),
            json!({"embedding_dimension": 3, "index_table": "sales.s1.idx"}),
            json!({"embedding_dimension": 3, "primary_key": "body"}),
        ] {
            assert!(VectorSync::parse(&spec_json(bad)).is_err());
        }
        assert_eq!(
            VectorSync::parse("{").unwrap_err(),
            VectorSyncError::BadSpec
        );
    }

    #[test]
    fn picks_set_rows_only() {
        let rows = vec![
            vec![Some("1".into()), Some("x".into()), Some("a".into())],
            vec![Some("2".into()), Some("y".into()), None],
            vec![None, Some("z".into()), Some("c".into())],
        ];
        let (picked, skipped) = pick(rows, 0, 2);
        assert_eq!(picked, vec![("1".to_string(), "a".to_string())]);
        assert_eq!(skipped, 2);
    }

    #[test]
    fn renders_one_delete_and_batched_inserts() {
        let index = LakeTable::parse("ml.s1.idx", "ml").unwrap();
        let rows: Vec<IndexRow> = (0..INSERT_BATCH + 1)
            .map(|i| IndexRow {
                key: format!("k'{i}"),
                text: Some("t".into()),
                embedding: "[1.0]".into(),
            })
            .collect();
        let sql = write_statements("lake", &index, ("id", Some("body")), &rows);
        assert_eq!(sql.len(), 3);
        assert_eq!(sql[0], "DELETE FROM \"lake\".\"s1\".\"idx\"");
        assert!(sql[1].starts_with(
            "INSERT INTO \"lake\".\"s1\".\"idx\" (\"id\", \"body\", \"embedding\") VALUES ('k''0', 't', '[1.0]'), "
        ));
        let vectors = write_statements("lake", &index, ("id", None), &rows[..1]);
        assert_eq!(
            vectors[1],
            "INSERT INTO \"lake\".\"s1\".\"idx\" (\"id\", \"embedding\") VALUES ('k''0', '[1.0]')"
        );
        assert_eq!(write_statements("lake", &index, ("id", None), &[]).len(), 1);
    }

    #[test]
    fn embeddings_pair_with_texts() {
        let picked = vec![("1".to_string(), "a".to_string())];
        let rows = embedded_rows(picked.clone(), vec![vec![0.5, 1.0]]).unwrap();
        assert_eq!(rows[0].embedding, "[0.5,1.0]");
        assert!(embedded_rows(picked, vec![]).is_err());
        let rows = vector_rows(vec![("1".into(), "[1, 2]".into())], 2).unwrap();
        assert_eq!(rows[0].embedding, "[1.0,2.0]");
    }
}
