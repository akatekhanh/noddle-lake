//! Parse the SQL text of a policy into the tree, refusing anything outside
//! business-spec policies.expression_language with INVALID_PARAMETER_VALUE.
//! The text is parsed once, when the policy is set; nothing downstream ever
//! sees it again as text.

use sqlparser::ast::{
    BinaryOperator, CaseWhen, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments,
    Ident, UnaryOperator, Value,
};
use sqlparser::dialect::AnsiDialect;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::Token;

use super::columns::TableColumns;
use super::expr::{ArithOp, CaseBranch, CompareOp, PolicyExpr};
use lake_kernel::domain::DomainError;

/// Longest accepted policy text, in bytes.
pub const MAX_EXPRESSION_LEN: usize = 4096;

const ALLOWED: &str = "a policy may use only this table's columns, literals, comparisons, \
     AND / OR / NOT, IN, IS [NOT] NULL, LIKE, CASE, arithmetic, current_user() and \
     is_account_group_member('<group>')";

fn refuse(what: impl std::fmt::Display) -> DomainError {
    DomainError::Invalid(format!(
        "{what} is not allowed in a policy expression; {ALLOWED}"
    ))
}

fn invalid(message: &str) -> DomainError {
    DomainError::Invalid(message.to_string())
}

/// Parse `sql` as one expression over `columns`.
pub fn parse_expression(sql: &str, columns: &TableColumns) -> Result<PolicyExpr, DomainError> {
    if sql.trim().is_empty() {
        return Err(invalid("the policy expression is empty"));
    }
    if sql.len() > MAX_EXPRESSION_LEN {
        return Err(DomainError::Invalid(format!(
            "the policy expression is longer than {MAX_EXPRESSION_LEN} bytes"
        )));
    }
    let syntax =
        |e: ParserError| DomainError::Invalid(format!("the policy expression does not parse: {e}"));
    let dialect = AnsiDialect {};
    let mut parser = Parser::new(&dialect).try_with_sql(sql).map_err(syntax)?;
    let expr = parser.parse_expr().map_err(syntax)?;
    if parser.peek_token().token != Token::EOF {
        return Err(invalid(
            "the policy must be a single expression with nothing after it",
        ));
    }
    Converter { columns }.convert(&expr)
}

/// Whether `text` is plain decimal number text (the tree's number format).
pub fn is_number_text(text: &str) -> bool {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (unsigned, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = match mantissa.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(mantissa),
    };
    let exponent_ok = exponent.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)));
    mantissa_ok && exponent_ok
}

fn number(text: &str) -> Result<PolicyExpr, DomainError> {
    let mut value = text.to_string();
    if value.starts_with('.') {
        value.insert(0, '0');
    }
    if value.ends_with('.') {
        value.push('0');
    }
    if !is_number_text(&value) {
        return Err(refuse(format!("the number {text}")));
    }
    Ok(PolicyExpr::Number { value })
}

fn text_literal(value: &str) -> Result<PolicyExpr, DomainError> {
    // Engines disagree on backslash escapes; refusing them keeps every
    // rendering of the tree unambiguous.
    if value.contains('\\') {
        return Err(invalid(
            "string literals in a policy may not contain a backslash",
        ));
    }
    Ok(PolicyExpr::text(value))
}

fn literal(value: &Value) -> Result<PolicyExpr, DomainError> {
    match value {
        Value::Number(text, false) => number(text),
        Value::SingleQuotedString(s) => text_literal(s),
        Value::Boolean(b) => Ok(PolicyExpr::boolean(*b)),
        Value::Null => Ok(PolicyExpr::Null),
        other => Err(refuse(format!("the literal {other}"))),
    }
}

/// `-x`, folded into a number literal when x is one.
pub fn negate(arg: PolicyExpr) -> PolicyExpr {
    match arg {
        PolicyExpr::Number { value } => {
            let flipped = match value.strip_prefix('-') {
                Some(positive) => positive.to_string(),
                None => format!("-{value}"),
            };
            PolicyExpr::Number { value: flipped }
        }
        other => PolicyExpr::Negate {
            arg: Box::new(other),
        },
    }
}

fn compare_op(op: &BinaryOperator) -> Option<CompareOp> {
    Some(match op {
        BinaryOperator::Eq => CompareOp::Eq,
        BinaryOperator::NotEq => CompareOp::NotEq,
        BinaryOperator::Lt => CompareOp::Lt,
        BinaryOperator::LtEq => CompareOp::LtEq,
        BinaryOperator::Gt => CompareOp::Gt,
        BinaryOperator::GtEq => CompareOp::GtEq,
        _ => return None,
    })
}

fn arith_op(op: &BinaryOperator) -> Option<ArithOp> {
    Some(match op {
        BinaryOperator::Plus => ArithOp::Add,
        BinaryOperator::Minus => ArithOp::Subtract,
        BinaryOperator::Multiply => ArithOp::Multiply,
        BinaryOperator::Divide => ArithOp::Divide,
        BinaryOperator::Modulo => ArithOp::Modulo,
        _ => return None,
    })
}

fn compare(cmp: CompareOp, left: PolicyExpr, right: PolicyExpr) -> PolicyExpr {
    PolicyExpr::Compare {
        cmp,
        left: Box::new(left),
        right: Box::new(right),
    }
}

/// `a AND b` with nested ANDs (or ORs) flattened into one list.
fn flatten(is_and: bool, left: PolicyExpr, right: PolicyExpr) -> Vec<PolicyExpr> {
    let mut args = Vec::new();
    for e in [left, right] {
        match (is_and, e) {
            (true, PolicyExpr::And { args: inner }) | (false, PolicyExpr::Or { args: inner }) => {
                args.extend(inner)
            }
            (_, other) => args.push(other),
        }
    }
    args
}

/// A plain call: no window, filter, ordering or parameters.
fn is_plain_call(f: &Function) -> bool {
    matches!(f.parameters, FunctionArguments::None)
        && f.filter.is_none()
        && f.null_treatment.is_none()
        && f.over.is_none()
        && f.within_group.is_empty()
        && !f.uses_odbc_syntax
}

fn arguments(f: &Function) -> Result<Vec<&Expr>, DomainError> {
    let list = match &f.args {
        FunctionArguments::None => return Ok(vec![]),
        FunctionArguments::List(list)
            if list.duplicate_treatment.is_none() && list.clauses.is_empty() =>
        {
            list
        }
        _ => return Err(refuse(format!("the call {f}"))),
    };
    let mut out = Vec::new();
    for arg in &list.args {
        match arg {
            FunctionArg::Unnamed(FunctionArgExpr::Expr(e)) => out.push(e),
            other => return Err(refuse(format!("the argument {other}"))),
        }
    }
    Ok(out)
}

fn group_member(args: &[&Expr]) -> Result<PolicyExpr, DomainError> {
    if let [Expr::Value(v)] = args
        && let Value::SingleQuotedString(group) = &v.value
        && !group.trim().is_empty()
    {
        return Ok(PolicyExpr::IsAccountGroupMember {
            group: group.clone(),
        });
    }
    Err(invalid(
        "is_account_group_member() takes one string literal, the name of an account group",
    ))
}

struct Converter<'a> {
    columns: &'a TableColumns,
}

impl Converter<'_> {
    fn convert(&self, expr: &Expr) -> Result<PolicyExpr, DomainError> {
        match expr {
            Expr::Identifier(ident) => self.column(ident),
            Expr::Value(v) => literal(&v.value),
            Expr::Nested(inner) => self.convert(inner),
            Expr::UnaryOp { op, expr } => self.unary(op, expr),
            Expr::BinaryOp { left, op, right } => self.binary(left, op, right),
            Expr::InList {
                expr,
                list,
                negated,
            } => self.in_list(expr, list, *negated),
            Expr::IsNull(arg) => self.is_null(arg, false),
            Expr::IsNotNull(arg) => self.is_null(arg, true),
            Expr::Like {
                negated,
                any: false,
                expr,
                pattern,
                escape_char: None,
            } => self.like(expr, pattern, *negated),
            Expr::Between {
                expr,
                negated,
                low,
                high,
            } => self.between(expr, *negated, (low, high)),
            Expr::Case {
                operand,
                conditions,
                else_result,
                ..
            } => self.case(operand.as_deref(), conditions, else_result.as_deref()),
            Expr::Function(f) => self.function(f),
            other => Err(refuse(other)),
        }
    }

    fn boxed(&self, expr: &Expr) -> Result<Box<PolicyExpr>, DomainError> {
        Ok(Box::new(self.convert(expr)?))
    }

    fn column(&self, ident: &Ident) -> Result<PolicyExpr, DomainError> {
        if let Some((name, _)) = self.columns.resolve(&ident.value) {
            return Ok(PolicyExpr::column(name));
        }
        if ident.quote_style.is_none() && ident.value.eq_ignore_ascii_case("current_user") {
            return Ok(PolicyExpr::CurrentUser);
        }
        Err(DomainError::Invalid(format!(
            "unknown column {:?}: a policy may reference only this table's columns",
            ident.value
        )))
    }

    fn unary(&self, op: &UnaryOperator, expr: &Expr) -> Result<PolicyExpr, DomainError> {
        match op {
            UnaryOperator::Not => Ok(PolicyExpr::Not {
                arg: self.boxed(expr)?,
            }),
            UnaryOperator::Plus => self.convert(expr),
            UnaryOperator::Minus => Ok(negate(self.convert(expr)?)),
            other => Err(refuse(format!("the operator {other}"))),
        }
    }

    fn binary(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
    ) -> Result<PolicyExpr, DomainError> {
        let (l, r) = (self.convert(left)?, self.convert(right)?);
        if let Some(cmp) = compare_op(op) {
            return Ok(compare(cmp, l, r));
        }
        if let Some(arith) = arith_op(op) {
            return Ok(PolicyExpr::Arith {
                arith,
                left: Box::new(l),
                right: Box::new(r),
            });
        }
        match op {
            BinaryOperator::And => Ok(PolicyExpr::And {
                args: flatten(true, l, r),
            }),
            BinaryOperator::Or => Ok(PolicyExpr::Or {
                args: flatten(false, l, r),
            }),
            other => Err(refuse(format!("the operator {other}"))),
        }
    }

    fn in_list(&self, arg: &Expr, list: &[Expr], negated: bool) -> Result<PolicyExpr, DomainError> {
        let mut items = Vec::with_capacity(list.len());
        for item in list {
            items.push(self.convert(item)?);
        }
        Ok(PolicyExpr::In {
            arg: self.boxed(arg)?,
            list: items,
            negated,
        })
    }

    fn is_null(&self, arg: &Expr, negated: bool) -> Result<PolicyExpr, DomainError> {
        Ok(PolicyExpr::IsNull {
            arg: self.boxed(arg)?,
            negated,
        })
    }

    fn like(&self, arg: &Expr, pattern: &Expr, negated: bool) -> Result<PolicyExpr, DomainError> {
        Ok(PolicyExpr::Like {
            arg: self.boxed(arg)?,
            pattern: self.boxed(pattern)?,
            negated,
        })
    }

    /// `x BETWEEN lo AND hi` is `x >= lo AND x <= hi`.
    fn between(
        &self,
        arg: &Expr,
        negated: bool,
        (low, high): (&Expr, &Expr),
    ) -> Result<PolicyExpr, DomainError> {
        let arg = self.convert(arg)?;
        let range = PolicyExpr::And {
            args: vec![
                compare(CompareOp::GtEq, arg.clone(), self.convert(low)?),
                compare(CompareOp::LtEq, arg, self.convert(high)?),
            ],
        };
        Ok(match negated {
            true => PolicyExpr::Not {
                arg: Box::new(range),
            },
            false => range,
        })
    }

    /// `CASE x WHEN v THEN ...` becomes `CASE WHEN x = v THEN ...`.
    fn case(
        &self,
        operand: Option<&Expr>,
        conditions: &[CaseWhen],
        else_result: Option<&Expr>,
    ) -> Result<PolicyExpr, DomainError> {
        let operand = operand.map(|o| self.convert(o)).transpose()?;
        let mut branches = Vec::with_capacity(conditions.len());
        for c in conditions {
            let value = self.convert(&c.condition)?;
            let when = match &operand {
                Some(o) => compare(CompareOp::Eq, o.clone(), value),
                None => value,
            };
            branches.push(CaseBranch {
                when,
                then: self.convert(&c.result)?,
            });
        }
        let otherwise = else_result.map(|e| self.boxed(e)).transpose()?;
        Ok(PolicyExpr::Case {
            branches,
            otherwise,
        })
    }

    fn function(&self, f: &Function) -> Result<PolicyExpr, DomainError> {
        let name = match f.name.0.as_slice() {
            [part] => part
                .as_ident()
                .map(|i| i.value.to_ascii_lowercase())
                .unwrap_or_default(),
            _ => String::new(),
        };
        if !is_plain_call(f) {
            return Err(refuse(format!("the call {f}")));
        }
        let args = arguments(f)?;
        match name.as_str() {
            "current_user" if args.is_empty() => Ok(PolicyExpr::CurrentUser),
            "is_account_group_member" => group_member(&args),
            _ => Err(refuse(format!("the function {}", f.name))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::columns::ColumnType;
    use super::*;

    fn cols() -> TableColumns {
        TableColumns::new(vec![
            ("id".into(), ColumnType::Number),
            ("region".into(), ColumnType::Text),
            ("email".into(), ColumnType::Text),
            ("active".into(), ColumnType::Boolean),
            ("day".into(), ColumnType::Temporal),
        ])
    }

    // covers("AC-POL-01")
    #[test]
    fn accepts_the_expression_language() {
        let accepted = [
            "region = 'eu'",
            "region IN ('eu', 'us') AND NOT active",
            "email IS NOT NULL OR id IS NULL",
            "email LIKE '%@example.com' AND email NOT LIKE 'x%'",
            "CASE WHEN is_account_group_member('admins') THEN email ELSE '***' END",
            "CASE region WHEN 'eu' THEN 1 ELSE 0 END = 1",
            "(id + 1) * 2 % 3 - -4 / 2 > 0.5",
            "current_user() = 'alice' OR CURRENT_USER = 'bob'",
            "id BETWEEN 1 AND 10",
            "\"Region\" = 'eu'",
            "TRUE",
            "NULL",
        ];
        for sql in accepted {
            assert!(parse_expression(sql, &cols()).is_ok(), "{sql}");
        }
    }

    // covers("AC-POL-01")
    #[test]
    fn refuses_everything_else() {
        let refused = [
            "id IN (SELECT id FROM other)",
            "EXISTS (SELECT 1)",
            "other_table.id = 1",
            "missing = 1",
            "upper(region) = 'EU'",
            "is_account_group_member(region)",
            "is_account_group_member('a', 'b')",
            "count(*) > 1",
            "region || 'x' = 'eux'",
            "region = 'a\\b'",
            "region ILIKE 'e%'",
            "CAST(id AS VARCHAR) = '1'",
            "id = 1; DROP TABLE t",
            "",
            "region = 'eu' region",
        ];
        for sql in refused {
            assert!(
                matches!(parse_expression(sql, &cols()), Err(DomainError::Invalid(_))),
                "{sql}"
            );
        }
    }

    #[test]
    fn normalizes_case_operands_numbers_and_names() {
        let e = parse_expression("CASE Region WHEN 'eu' THEN -.5 END", &cols()).unwrap();
        let PolicyExpr::Case { branches, .. } = e else {
            panic!("not a case: {e:?}");
        };
        assert_eq!(
            branches[0].when,
            compare(
                CompareOp::Eq,
                PolicyExpr::column("region"),
                PolicyExpr::text("eu")
            )
        );
        assert_eq!(
            branches[0].then,
            PolicyExpr::Number {
                value: "-0.5".into()
            }
        );
        assert!(is_number_text("1e+3") && is_number_text("-12.50"));
        assert!(!is_number_text("1e") && !is_number_text("0x1F") && !is_number_text("1.2.3"));
    }
}
