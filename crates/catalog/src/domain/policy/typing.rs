//! Type check of a parsed policy, as far as the table schema allows: a row
//! filter must be boolean, a mask must have its column's type. Columns of
//! types the check does not model, and NULL, match anything.

use std::fmt;

use super::columns::{ColumnType, TableColumns};
use super::expr::{ArithOp, CaseBranch, PolicyExpr};
use lake_kernel::domain::DomainError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty {
    Known(ColumnType),
    Null,
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Known(t) => t.fmt(f),
            Ty::Null => f.write_str("null"),
        }
    }
}

const BOOLEAN: Ty = Ty::Known(ColumnType::Boolean);
const NUMBER: Ty = Ty::Known(ColumnType::Number);
const TEXT: Ty = Ty::Known(ColumnType::Text);
const TEMPORAL: Ty = Ty::Known(ColumnType::Temporal);

/// Whether values of the two types can be compared or mixed. Strings meet
/// dates because engines read date literals from strings.
fn compatible(a: Ty, b: Ty) -> bool {
    match (a, b) {
        (Ty::Null, _) | (_, Ty::Null) => true,
        (Ty::Known(ColumnType::Other), _) | (_, Ty::Known(ColumnType::Other)) => true,
        (Ty::Known(ColumnType::Text), Ty::Known(ColumnType::Temporal))
        | (Ty::Known(ColumnType::Temporal), Ty::Known(ColumnType::Text)) => true,
        (x, y) => x == y,
    }
}

fn mismatch(what: &str, found: Ty, wanted: Ty) -> DomainError {
    DomainError::Invalid(format!("{what} must be {wanted}, not {found}"))
}

fn expect(what: &str, found: Ty, wanted: Ty) -> Result<(), DomainError> {
    if compatible(found, wanted) {
        Ok(())
    } else {
        Err(mismatch(what, found, wanted))
    }
}

struct Checker<'a> {
    columns: &'a TableColumns,
}

impl Checker<'_> {
    fn type_of(&self, e: &PolicyExpr) -> Result<Ty, DomainError> {
        match e {
            PolicyExpr::Column { name } => Ok(self
                .columns
                .resolve(name)
                .map_or(Ty::Known(ColumnType::Other), |(_, t)| Ty::Known(t))),
            PolicyExpr::Null => Ok(Ty::Null),
            PolicyExpr::Boolean { .. } | PolicyExpr::IsAccountGroupMember { .. } => Ok(BOOLEAN),
            PolicyExpr::Number { .. } => Ok(NUMBER),
            PolicyExpr::Text { .. } | PolicyExpr::CurrentUser => Ok(TEXT),
            PolicyExpr::Not { arg } => self.logical(std::slice::from_ref(arg.as_ref())),
            PolicyExpr::And { args } | PolicyExpr::Or { args } => self.logical(args),
            PolicyExpr::Compare { left, right, .. } => self.comparison(left, right),
            PolicyExpr::Arith { arith, left, right } => self.arithmetic(*arith, left, right),
            PolicyExpr::Negate { arg } => {
                self.arithmetic(ArithOp::Multiply, &PolicyExpr::Null, arg)
            }
            PolicyExpr::In { arg, list, .. } => self.membership(arg, list),
            PolicyExpr::IsNull { arg, .. } => self.type_of(arg).map(|_| BOOLEAN),
            PolicyExpr::Like { arg, pattern, .. } => self.like(arg, pattern),
            PolicyExpr::Case {
                branches,
                otherwise,
            } => self.case(branches, otherwise.as_deref()),
        }
    }

    fn logical(&self, args: &[PolicyExpr]) -> Result<Ty, DomainError> {
        for a in args {
            expect("an operand of AND / OR / NOT", self.type_of(a)?, BOOLEAN)?;
        }
        Ok(BOOLEAN)
    }

    fn comparison(&self, left: &PolicyExpr, right: &PolicyExpr) -> Result<Ty, DomainError> {
        let (l, r) = (self.type_of(left)?, self.type_of(right)?);
        if !compatible(l, r) {
            return Err(DomainError::Invalid(format!(
                "cannot compare a {l} with a {r}"
            )));
        }
        Ok(BOOLEAN)
    }

    /// Numbers with numbers; a date/time plus or minus a number stays one.
    fn arithmetic(
        &self,
        arith: ArithOp,
        left: &PolicyExpr,
        right: &PolicyExpr,
    ) -> Result<Ty, DomainError> {
        let (l, r) = (self.type_of(left)?, self.type_of(right)?);
        let shifts_time = matches!(arith, ArithOp::Add | ArithOp::Subtract);
        if shifts_time && (l == TEMPORAL || r == TEMPORAL) {
            expect(
                "the other operand of date/time arithmetic",
                if l == TEMPORAL { r } else { l },
                NUMBER,
            )?;
            return Ok(TEMPORAL);
        }
        expect("an operand of arithmetic", l, NUMBER)?;
        expect("an operand of arithmetic", r, NUMBER)?;
        Ok(NUMBER)
    }

    fn membership(&self, arg: &PolicyExpr, list: &[PolicyExpr]) -> Result<Ty, DomainError> {
        let a = self.type_of(arg)?;
        for item in list {
            let t = self.type_of(item)?;
            if !compatible(a, t) {
                return Err(DomainError::Invalid(format!(
                    "an IN list item is a {t} but the value is a {a}"
                )));
            }
        }
        Ok(BOOLEAN)
    }

    fn like(&self, arg: &PolicyExpr, pattern: &PolicyExpr) -> Result<Ty, DomainError> {
        expect("the value of LIKE", self.type_of(arg)?, TEXT)?;
        expect("the pattern of LIKE", self.type_of(pattern)?, TEXT)?;
        Ok(BOOLEAN)
    }

    /// Conditions are boolean; every result has one type, the CASE's.
    fn case(
        &self,
        branches: &[CaseBranch],
        otherwise: Option<&PolicyExpr>,
    ) -> Result<Ty, DomainError> {
        let mut result = Ty::Null;
        let mut results: Vec<&PolicyExpr> = Vec::new();
        for b in branches {
            expect("a WHEN condition", self.type_of(&b.when)?, BOOLEAN)?;
            results.push(&b.then);
        }
        results.extend(otherwise);
        for r in results {
            let t = self.type_of(r)?;
            if !compatible(result, t) {
                return Err(DomainError::Invalid(format!(
                    "CASE results must have one type, found a {result} and a {t}"
                )));
            }
            if result == Ty::Null {
                result = t;
            }
        }
        Ok(result)
    }
}

/// A row filter is a boolean expression over the table's columns.
pub fn check_row_filter(e: &PolicyExpr, columns: &TableColumns) -> Result<(), DomainError> {
    let t = Checker { columns }.type_of(e)?;
    expect("a row filter", t, BOOLEAN)
}

/// A column mask is an expression of the masked column's type.
pub fn check_column_mask(
    e: &PolicyExpr,
    column: (&str, ColumnType),
    columns: &TableColumns,
) -> Result<(), DomainError> {
    let t = Checker { columns }.type_of(e)?;
    let (name, column_type) = column;
    expect(
        &format!("the mask of column {name}"),
        t,
        Ty::Known(column_type),
    )
}

#[cfg(test)]
mod tests {
    use super::super::parse::parse_expression;
    use super::*;

    fn cols() -> TableColumns {
        TableColumns::new(vec![
            ("id".into(), ColumnType::Number),
            ("region".into(), ColumnType::Text),
            ("active".into(), ColumnType::Boolean),
            ("day".into(), ColumnType::Temporal),
            ("blob".into(), ColumnType::Other),
        ])
    }

    fn filter(sql: &str) -> Result<(), DomainError> {
        check_row_filter(&parse_expression(sql, &cols())?, &cols())
    }

    fn mask(column: &str, sql: &str) -> Result<(), DomainError> {
        let c = cols();
        let (name, t) = c.resolve(column).unwrap();
        check_column_mask(&parse_expression(sql, &c)?, (name, t), &c)
    }

    // covers("AC-POL-02")
    #[test]
    fn filters_are_boolean_and_masks_keep_the_column_type() {
        for ok in [
            "region = 'eu' AND active",
            "day > '2026-01-01' AND day - 1 < day",
            "blob = 1",
        ] {
            assert!(filter(ok).is_ok(), "{ok}");
        }
        for bad in [
            "region",
            "id + 1",
            "region = 5",
            "region + 1 > 0",
            "id LIKE 'x%'",
            "NOT region",
            "id IN (1, 'a')",
        ] {
            assert!(filter(bad).is_err(), "{bad}");
        }
        let masks = [
            (
                "region",
                "CASE WHEN is_account_group_member('g') THEN region ELSE '***' END",
                true,
            ),
            ("region", "NULL", true),
            ("id", "id * 0", true),
            ("id", "'hidden'", false),
            ("region", "CASE WHEN active THEN region ELSE 0 END", false),
            ("active", "region = 'eu'", true),
        ];
        for (column, sql, ok) in masks {
            assert_eq!(mask(column, sql).is_ok(), ok, "{column}: {sql}");
        }
    }
}
