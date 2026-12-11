//! Postgres names this crate accepts from the control plane: plain lowercase
//! identifiers only, so every one can be quoted the same way and none needs
//! case folding to match the catalog.

use std::fmt;

use super::DomainError;

/// Postgres truncates identifiers longer than this (NAMEDATALEN - 1).
pub const MAX_IDENT: usize = 63;

/// A double-quoted identifier.
pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A single-quoted string literal (standard_conforming_strings on).
pub fn quote_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// `[a-z_][a-z0-9_]*`, at most 63 bytes.
pub fn check_ident(name: &str) -> Result<(), DomainError> {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if first_ok && rest_ok && name.len() <= MAX_IDENT {
        Ok(())
    } else {
        Err(DomainError::Invalid(format!(
            "{name:?} is not a plain Postgres name (lowercase letters, digits, underscores; at most {MAX_IDENT})"
        )))
    }
}

/// `schema.table` in a database; a bare `table` lives in `public`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PgTable {
    pub schema: String,
    pub table: String,
}

impl PgTable {
    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let (schema, table) = match text.split_once('.') {
            Some((schema, table)) => (schema, table),
            None => ("public", text),
        };
        check_ident(schema)?;
        check_ident(table)?;
        Ok(PgTable {
            schema: schema.to_string(),
            table: table.to_string(),
        })
    }

    /// `"schema"."table"`
    pub fn quoted(&self) -> String {
        format!("{}.{}", quote_ident(&self.schema), quote_ident(&self.table))
    }
}

impl fmt::Display for PgTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.schema, self.table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_and_quoted_safely() {
        assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
        assert_eq!(quote_literal("it's"), "'it''s'");
        let t = PgTable::parse("orders").unwrap();
        assert_eq!(t.to_string(), "public.orders");
        assert_eq!(t.quoted(), "\"public\".\"orders\"");
        assert_eq!(PgTable::parse("app.orders_2026").unwrap().schema, "app");
        for bad in ["", "A", "a.b.c", "1x", "a-b", "a;drop", &"x".repeat(64)] {
            assert!(PgTable::parse(bad).is_err(), "{bad}");
        }
    }
}
