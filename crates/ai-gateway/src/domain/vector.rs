//! Vector index queries: the statement that reads an index table, and a
//! brute-force cosine top-k over its rows (indexes are small catalog
//! tables; the embedding column holds a JSON array of numbers).

use serde_json::{Map, Value};

use super::AiError;
use lake_query_gateway::domain::statement::alias;

/// The index table's vector column (metastore `EMBEDDING_COLUMN`).
pub const EMBEDDING_COLUMN: &str = "embedding";
/// Largest num_results (openapi queryVectorIndex).
pub const MAX_RESULTS: u32 = 100;

/// `"name"`, quotes doubled.
pub fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn literal(v: &Value) -> Result<String, AiError> {
    match v {
        Value::String(s) => Ok(format!("'{}'", s.replace('\'', "''"))),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.to_string()),
        _ => Err(AiError::Invalid(
            "INVALID_PARAMETER_VALUE: a filter value is a string, number or boolean".into(),
        )),
    }
}

/// What one index query reads.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexRead<'a> {
    /// `catalog.schema.table` of the index table.
    pub table: &'a str,
    /// Columns the caller may ask for (key and text column).
    pub allowed: &'a [String],
    pub columns: &'a [String],
    pub filters: Option<&'a Map<String, Value>>,
}

/// The SELECT of the requested columns plus the embedding, filtered by
/// equality; every name is checked against the index's columns.
pub fn select_sql(read: &IndexRead<'_>) -> Result<String, AiError> {
    let unknown = |c: &str| {
        AiError::Invalid(format!(
            "INVALID_PARAMETER_VALUE: {c} is not a column of this index"
        ))
    };
    let mut parts = read.table.splitn(3, '.');
    let (Some(catalog), Some(schema), Some(table)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(AiError::Unavailable(
            "the index table name is malformed".into(),
        ));
    };
    let mut select = Vec::with_capacity(read.columns.len() + 1);
    for c in read.columns {
        if !read.allowed.contains(c) {
            return Err(unknown(c));
        }
        select.push(ident(c));
    }
    select.push(ident(EMBEDDING_COLUMN));
    let mut sql = format!(
        "SELECT {} FROM {}.{}.{}",
        select.join(", "),
        ident(&alias(catalog)),
        ident(schema),
        ident(table)
    );
    let mut wheres = Vec::new();
    for (c, v) in read.filters.into_iter().flatten() {
        if !read.allowed.contains(c) {
            return Err(unknown(c));
        }
        wheres.push(format!("{} = {}", ident(c), literal(v)?));
    }
    if !wheres.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&wheres.join(" AND "));
    }
    Ok(sql)
}

/// A stored embedding: a JSON array of numbers (or a list value).
pub fn parse_embedding(v: &Value) -> Option<Vec<f64>> {
    let parsed;
    let list = match v {
        Value::String(s) => {
            parsed = serde_json::from_str::<Value>(s).ok()?;
            parsed.as_array()?
        }
        Value::Array(a) => a,
        _ => return None,
    };
    list.iter().map(Value::as_f64).collect()
}

/// Cosine similarity; None when the lengths differ or a norm is zero.
pub fn cosine(a: &[f64], b: &[f64]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f64>().sqrt();
    (na > 0.0 && nb > 0.0).then(|| dot / (na * nb))
}

/// The `k` rows most similar to `query` as (row index, score), best first;
/// ties keep row order. Rows without a usable vector are skipped.
pub fn top_k(query: &[f64], rows: &[Option<Vec<f64>>], k: usize) -> Vec<(usize, f64)> {
    let mut scored: Vec<(usize, f64)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((i, cosine(query, v.as_deref()?)?)))
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.truncate(k);
    scored
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ranks_by_cosine_and_skips_bad_rows() {
        let rows = vec![
            Some(vec![1.0, 0.0]),
            Some(vec![0.0, 1.0]),
            None,
            Some(vec![1.0, 1.0]),
            Some(vec![1.0, 2.0, 3.0]),
            Some(vec![0.0, 0.0]),
        ];
        let top = top_k(&[1.0, 0.1], &rows, 2);
        assert_eq!(top.iter().map(|t| t.0).collect::<Vec<_>>(), vec![0, 3]);
        assert!((top[0].1 - 0.995).abs() < 0.001);
        assert_eq!(top_k(&[1.0, 0.0], &rows, 10).len(), 3);
        assert_eq!(cosine(&[1.0], &[-1.0]), Some(-1.0));
    }

    #[test]
    fn ties_keep_row_order() {
        let rows = vec![Some(vec![2.0, 0.0]), Some(vec![1.0, 0.0])];
        assert_eq!(top_k(&[1.0, 0.0], &rows, 2)[0].0, 0);
    }

    #[test]
    fn parses_stored_embeddings() {
        assert_eq!(parse_embedding(&json!("[1, 2.5]")), Some(vec![1.0, 2.5]));
        assert_eq!(parse_embedding(&json!([0.5])), Some(vec![0.5]));
        assert_eq!(parse_embedding(&json!("[\"x\"]")), None);
        assert_eq!(parse_embedding(&Value::Null), None);
    }

    #[test]
    fn builds_a_checked_select() {
        let allowed = vec!["id".to_string(), "body".to_string()];
        let filters = json!({"id": "a'b"});
        let read = IndexRead {
            table: "main.docs.idx",
            allowed: &allowed,
            columns: &allowed,
            filters: filters.as_object(),
        };
        assert_eq!(
            select_sql(&read).unwrap(),
            "SELECT \"id\", \"body\", \"embedding\" FROM \"lake_main\".\"docs\".\"idx\" WHERE \"id\" = 'a''b'"
        );
        let bad = vec!["secret".to_string()];
        let read = IndexRead {
            columns: &bad,
            ..read
        };
        assert!(matches!(select_sql(&read), Err(AiError::Invalid(_))));
    }
}
