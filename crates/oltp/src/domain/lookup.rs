//! Online lookups (phase 17, P17c): the one statement that reads rows of an
//! online table by primary key. Keys travel as bound text arrays (one per
//! key column, `unnest`ed together) and are compared with each column's
//! text form, so no value is ever spliced into SQL and any key type works.
//! Columns are quoted identifiers; the table is a checked plain name.

use super::DomainError;
use super::names::{PgTable, quote_ident};

/// Most keys one lookup reads.
pub const MAX_LOOKUP_KEYS: usize = 1000;
/// Most columns one lookup returns.
pub const MAX_LOOKUP_COLUMNS: usize = 200;

/// One lookup: the table, its key columns (in order) and the columns to
/// return besides the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookupQuery {
    pub table: PgTable,
    pub key_columns: Vec<String>,
    pub columns: Vec<String>,
}

fn check_column(name: &str) -> Result<(), DomainError> {
    if name.is_empty() || name.len() > 128 || name.contains('\0') {
        return Err(DomainError::Invalid(format!(
            "{name:?} is not a column name"
        )));
    }
    Ok(())
}

impl LookupQuery {
    /// The statement: `$1..$n` are text arrays of equal length, one per key
    /// column. Each row answers the key's text forms and the row as JSON.
    pub fn sql(&self) -> Result<String, DomainError> {
        if self.key_columns.is_empty() || self.columns.len() > MAX_LOOKUP_COLUMNS {
            return Err(DomainError::Invalid(format!(
                "a lookup has 1 or more key columns and at most {MAX_LOOKUP_COLUMNS} columns"
            )));
        }
        for c in self.key_columns.iter().chain(&self.columns) {
            check_column(c)?;
        }
        let mut select: Vec<String> = self.key_columns.iter().map(|c| quote_ident(c)).collect();
        for c in &self.columns {
            let q = quote_ident(c);
            if !select.contains(&q) {
                select.push(q);
            }
        }
        let keys_text: Vec<String> = self
            .key_columns
            .iter()
            .map(|c| format!("r.{}::text", quote_ident(c)))
            .collect();
        let params: Vec<String> = (1..=self.key_columns.len())
            .map(|i| format!("${i}::text[]"))
            .collect();
        let names: Vec<String> = (0..self.key_columns.len())
            .map(|i| format!("k{i}"))
            .collect();
        Ok(format!(
            "SELECT ARRAY[{keys}] AS lookup_key, to_jsonb(r) AS lookup_row \
             FROM (SELECT {select} FROM {table}) AS r \
             WHERE ({keys}) IN (SELECT {names} FROM unnest({params}) AS k({names}))",
            keys = keys_text.join(", "),
            select = select.join(", "),
            table = self.table.quoted(),
            names = names.join(", "),
            params = params.join(", "),
        ))
    }
}

/// The key arrays to bind, one per key column, from keys given row-wise;
/// a key with the wrong number of parts is refused.
pub fn key_columns(keys: &[Vec<String>], width: usize) -> Result<Vec<Vec<String>>, DomainError> {
    if keys.len() > MAX_LOOKUP_KEYS {
        return Err(DomainError::Invalid(format!(
            "a lookup reads at most {MAX_LOOKUP_KEYS} keys"
        )));
    }
    let mut out = vec![Vec::with_capacity(keys.len()); width];
    for key in keys {
        if key.len() != width {
            return Err(DomainError::Invalid(format!(
                "a key has {} parts, the table has {width} key columns",
                key.len()
            )));
        }
        for (column, part) in out.iter_mut().zip(key) {
            column.push(part.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> LookupQuery {
        LookupQuery {
            table: PgTable::parse("online.s__customers").unwrap(),
            key_columns: vec!["region".into(), "id".into()],
            columns: vec!["spend".into(), "Visits\"x".into(), "id".into()],
        }
    }

    // covers("AC-AI17-45")
    #[test]
    fn keys_are_bound_arrays_and_names_are_quoted() {
        let sql = query().sql().unwrap();
        assert_eq!(
            sql,
            "SELECT ARRAY[r.\"region\"::text, r.\"id\"::text] AS lookup_key, to_jsonb(r) AS lookup_row \
             FROM (SELECT \"region\", \"id\", \"spend\", \"Visits\"\"x\" FROM \"online\".\"s__customers\") AS r \
             WHERE (r.\"region\"::text, r.\"id\"::text) IN \
             (SELECT k0, k1 FROM unnest($1::text[], $2::text[]) AS k(k0, k1))"
        );
        let mut bad = query();
        bad.key_columns.clear();
        assert!(bad.sql().is_err());
        let mut bad = query();
        bad.columns.push(String::new());
        assert!(bad.sql().is_err());
    }

    #[test]
    fn keys_are_transposed_into_one_array_per_column() {
        let keys = vec![
            vec!["eu".to_string(), "1".to_string()],
            vec!["us".to_string(), "2".to_string()],
        ];
        assert_eq!(
            key_columns(&keys, 2).unwrap(),
            vec![vec!["eu", "us"], vec!["1", "2"]]
        );
        assert!(key_columns(&[vec!["x".to_string()]], 2).is_err());
        let many = vec![vec!["1".to_string()]; MAX_LOOKUP_KEYS + 1];
        assert!(key_columns(&many, 1).is_err());
    }
}
