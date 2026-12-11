//! Securable names as validated value objects.

use std::fmt;

use super::DomainError;

/// One level of a three-level name (catalog, schema or table).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    pub const MAX_LEN: usize = 255;

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let err = |why| Err(DomainError::InvalidName(raw.to_string(), why));
        if raw.is_empty() {
            return err("must not be empty");
        }
        if raw.chars().count() > Self::MAX_LEN {
            return err("longer than 255 characters");
        }
        if raw.trim() != raw {
            return err("leading or trailing whitespace");
        }
        if raw.chars().any(|c| c == '.' || c == '/' || c.is_control()) {
            return err("must not contain '.', '/' or control characters");
        }
        Ok(Name(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn split<const N: usize>(raw: &str) -> Result<[Name; N], DomainError> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != N {
        return Err(DomainError::InvalidName(
            raw.to_string(),
            "wrong number of name parts",
        ));
    }
    let names: Vec<Name> = parts
        .into_iter()
        .map(Name::parse)
        .collect::<Result<_, _>>()?;
    Ok(names.try_into().expect("length checked"))
}

/// `catalog.schema`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaFullName {
    pub catalog: Name,
    pub schema: Name,
}

impl SchemaFullName {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let [catalog, schema] = split::<2>(raw)?;
        Ok(SchemaFullName { catalog, schema })
    }
}

/// `catalog.schema.table`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableFullName {
    pub catalog: Name,
    pub schema: Name,
    pub table: Name,
}

impl TableFullName {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let [catalog, schema, table] = split::<3>(raw)?;
        Ok(TableFullName {
            catalog,
            schema,
            table,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_validated() {
        assert!(Name::parse("sales_2026").is_ok());
        assert!(Name::parse("").is_err());
        assert!(Name::parse("a.b").is_err());
        assert!(Name::parse(" a").is_err());
        assert!(Name::parse(&"x".repeat(256)).is_err());
    }

    #[test]
    fn full_names_split_into_levels() {
        let t = TableFullName::parse("c.s.t").unwrap();
        assert_eq!(
            (t.catalog.as_str(), t.schema.as_str(), t.table.as_str()),
            ("c", "s", "t")
        );
        assert!(TableFullName::parse("c.s").is_err());
        assert!(SchemaFullName::parse("c.s.t").is_err());
    }
}
