//! Row filters and column masks (business-spec policies; architecture
//! policy_layer, P-AUTHZ-01). A MANAGE holder writes SQL text; it is parsed
//! and checked against policies.expression_language once, when set, and kept
//! as a tree. Per query the tree is compiled for the calling principal into a
//! dialect-neutral tree that the query gateway applies as a rewrite.

mod columns;
mod compile;
mod expr;
mod parse;
mod typing;

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

pub use columns::{ColumnType, TableColumns};
pub use compile::{Identity, compile, is_inert_filter, is_inert_mask, like_matches};
pub use expr::{ArithOp, CaseBranch, CompareOp, PolicyExpr};
pub use parse::{MAX_EXPRESSION_LEN, is_number_text, parse_expression};

use lake_kernel::domain::DomainError;

/// One stored row filter or column mask.
#[derive(Clone, Debug, PartialEq)]
pub struct Policy {
    /// The SQL text as written.
    pub sql: String,
    /// The parsed, checked tree.
    pub expression: PolicyExpr,
    pub updated_by: String,
    pub updated_at: DateTime<Utc>,
}

/// Every policy of one table: at most one row filter, one mask per column.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TablePolicies {
    pub row_filter: Option<Policy>,
    /// Column name (schema spelling) -> mask.
    pub column_masks: BTreeMap<String, Policy>,
}

impl TablePolicies {
    pub fn is_empty(&self) -> bool {
        self.row_filter.is_none() && self.column_masks.is_empty()
    }

    /// Groups any policy of the table asks about.
    pub fn groups(&self) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for p in self.row_filter.iter().chain(self.column_masks.values()) {
            all.extend(p.expression.groups());
        }
        all
    }

    /// The table's policies as they apply to one principal. Inert ones are
    /// left out: a filter that admits every row, a mask that changes nothing.
    pub fn compile(&self, who: &Identity<'_>) -> CompiledPolicies {
        let row_filter = self
            .row_filter
            .as_ref()
            .map(|p| compile(&p.expression, who))
            .filter(|c| !is_inert_filter(c));
        let mut column_masks = BTreeMap::new();
        for (column, p) in &self.column_masks {
            let c = compile(&p.expression, who);
            if !is_inert_mask(&c, column) {
                column_masks.insert(column.clone(), c);
            }
        }
        CompiledPolicies {
            row_filter,
            column_masks,
        }
    }
}

/// Policies compiled for one principal, inert ones left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompiledPolicies {
    pub row_filter: Option<PolicyExpr>,
    pub column_masks: BTreeMap<String, PolicyExpr>,
}

impl CompiledPolicies {
    /// True when no policy changes what the principal reads.
    pub fn is_inert(&self) -> bool {
        self.row_filter.is_none() && self.column_masks.is_empty()
    }
}

fn require_columns(columns: &TableColumns) -> Result<(), DomainError> {
    if columns.is_empty() {
        return Err(DomainError::Invalid(
            "the table has no columns yet; set policies after its schema exists".into(),
        ));
    }
    Ok(())
}

/// Parse and check a row filter for a table with `columns`.
pub fn row_filter(sql: &str, columns: &TableColumns) -> Result<PolicyExpr, DomainError> {
    require_columns(columns)?;
    let e = parse_expression(sql, columns)?;
    typing::check_row_filter(&e, columns)?;
    Ok(e)
}

/// Parse and check the mask of `column`; returns the column's schema
/// spelling and the tree.
pub fn column_mask(
    column: &str,
    sql: &str,
    columns: &TableColumns,
) -> Result<(String, PolicyExpr), DomainError> {
    require_columns(columns)?;
    let (name, column_type) = columns.resolve(column).ok_or_else(|| {
        DomainError::Invalid(format!("the table has no column {column:?} to mask"))
    })?;
    let e = parse_expression(sql, columns)?;
    typing::check_column_mask(&e, (name, column_type), columns)?;
    Ok((name.to_string(), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols() -> TableColumns {
        TableColumns::new(vec![
            ("id".into(), ColumnType::Number),
            ("email".into(), ColumnType::Text),
        ])
    }

    fn policy(e: PolicyExpr) -> Policy {
        Policy {
            sql: String::new(),
            expression: e,
            updated_by: "owner".into(),
            updated_at: Utc::now(),
        }
    }

    // covers("AC-POL-03")
    #[test]
    fn compiles_a_table_and_leaves_inert_policies_out() {
        let filter = row_filter("is_account_group_member('g') OR id > 10", &cols()).unwrap();
        let (column, mask) = column_mask(
            "EMAIL",
            "CASE WHEN is_account_group_member('g') THEN email ELSE NULL END",
            &cols(),
        )
        .unwrap();
        assert_eq!(column, "email");
        let table = TablePolicies {
            row_filter: Some(policy(filter)),
            column_masks: BTreeMap::from([(column, policy(mask))]),
        };
        assert_eq!(table.groups(), BTreeSet::from(["g".to_string()]));
        let member = BTreeSet::from(["g".to_string()]);
        let none = BTreeSet::new();
        let exempt = table.compile(&Identity {
            name: "a",
            groups: &member,
        });
        assert!(exempt.is_inert());
        let other = table.compile(&Identity {
            name: "b",
            groups: &none,
        });
        assert!(!other.is_inert());
        assert_eq!(other.column_masks["email"], PolicyExpr::Null);
        assert!(column_mask("nope", "NULL", &cols()).is_err());
        assert!(row_filter("TRUE", &TableColumns::default()).is_err());
    }
}
