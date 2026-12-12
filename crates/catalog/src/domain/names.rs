//! Three-level securable names (`catalog.schema.table`) as validated value
//! objects; each level is a kernel `Name`.

use lake_kernel::domain::{DomainError, Name};

fn split<const N: usize>(raw: &str) -> Result<[Name; N], DomainError> {
    let wrong_count = || DomainError::InvalidName(raw.to_string(), "wrong number of name parts");
    let names: Vec<Name> = raw.split('.').map(Name::parse).collect::<Result<_, _>>()?;
    names.try_into().map_err(|_| wrong_count())
}

/// `catalog.schema`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaFullName {
    pub catalog: Name,
    pub schema: Name,
}

impl SchemaFullName {
    /// Exactly two valid levels.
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
    /// Exactly three valid levels.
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
