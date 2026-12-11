//! The compiled policy tree resolvePolicies returns
//! (contracts/openapi.yaml#/components/schemas/PolicyExpression), and its
//! rendering as a sqlparser expression. The tree is never turned into text by
//! hand: every node becomes an AST node, and the statement is rendered once.

use serde::Deserialize;
use sqlparser::ast::{
    BinaryOperator, CaseWhen, Expr, Ident, UnaryOperator, Value,
    helpers::attached_token::AttachedToken,
};

/// Alias of the mart inside the rewritten derived table; policy columns are
/// qualified with it so they always mean stored values, never an alias.
pub const SOURCE_ALIAS: &str = "lake_policy_source";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum CompareOp {
    #[serde(rename = "=")]
    Eq,
    #[serde(rename = "<>")]
    NotEq,
    #[serde(rename = "<")]
    Lt,
    #[serde(rename = "<=")]
    LtEq,
    #[serde(rename = ">")]
    Gt,
    #[serde(rename = ">=")]
    GtEq,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum ArithOp {
    #[serde(rename = "+")]
    Add,
    #[serde(rename = "-")]
    Subtract,
    #[serde(rename = "*")]
    Multiply,
    #[serde(rename = "/")]
    Divide,
    #[serde(rename = "%")]
    Modulo,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CaseBranch {
    pub when: PolicyExpr,
    pub then: PolicyExpr,
}

/// A compiled node. current_user() and group tests are folded by the policy
/// layer; a tree that still holds one does not deserialize (fails closed).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PolicyExpr {
    Column {
        name: String,
    },
    Null,
    Boolean {
        value: bool,
    },
    Number {
        value: String,
    },
    #[serde(rename = "string")]
    Text {
        value: String,
    },
    Not {
        arg: Box<PolicyExpr>,
    },
    And {
        args: Vec<PolicyExpr>,
    },
    Or {
        args: Vec<PolicyExpr>,
    },
    Compare {
        cmp: CompareOp,
        left: Box<PolicyExpr>,
        right: Box<PolicyExpr>,
    },
    Arith {
        arith: ArithOp,
        left: Box<PolicyExpr>,
        right: Box<PolicyExpr>,
    },
    Negate {
        arg: Box<PolicyExpr>,
    },
    In {
        arg: Box<PolicyExpr>,
        list: Vec<PolicyExpr>,
        negated: bool,
    },
    IsNull {
        arg: Box<PolicyExpr>,
        negated: bool,
    },
    Like {
        arg: Box<PolicyExpr>,
        pattern: Box<PolicyExpr>,
        negated: bool,
    },
    Case {
        branches: Vec<CaseBranch>,
        #[serde(rename = "else")]
        otherwise: Option<Box<PolicyExpr>>,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("the policy layer sent an expression the gateway cannot render: {0}")]
pub struct RenderError(pub String);

/// A quoted identifier.
pub fn quoted(name: &str) -> Ident {
    Ident::with_quote('"', name)
}

/// `lake_policy_source."<column>"`
pub fn source_column(name: &str) -> Expr {
    Expr::CompoundIdentifier(vec![Ident::new(SOURCE_ALIAS), quoted(name)])
}

fn value(v: Value) -> Expr {
    Expr::Value(v.with_empty_span())
}

fn is_number_text(text: &str) -> bool {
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
    mantissa_ok && exponent.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
}

fn leaf(e: &PolicyExpr) -> Result<Option<Expr>, RenderError> {
    Ok(Some(match e {
        PolicyExpr::Column { name } => source_column(name),
        PolicyExpr::Null => value(Value::Null),
        PolicyExpr::Boolean { value: b } => value(Value::Boolean(*b)),
        PolicyExpr::Number { value: n } if is_number_text(n) => {
            value(Value::Number(n.clone(), false))
        }
        PolicyExpr::Number { value: n } => return Err(RenderError(format!("number {n:?}"))),
        PolicyExpr::Text { value: t } if !t.contains('\\') => {
            value(Value::SingleQuotedString(t.clone()))
        }
        PolicyExpr::Text { .. } => return Err(RenderError("a string with a backslash".into())),
        _ => return Ok(None),
    }))
}

/// An operand: leaves as they are, anything else in parentheses, so the
/// rendered text keeps the tree's structure whatever the precedence rules.
fn operand(e: &PolicyExpr) -> Result<Box<Expr>, RenderError> {
    if let Some(l) = leaf(e)? {
        return Ok(Box::new(l));
    }
    Ok(Box::new(Expr::Nested(Box::new(to_sql(e)?))))
}

fn binary(left: &PolicyExpr, op: BinaryOperator, right: &PolicyExpr) -> Result<Expr, RenderError> {
    Ok(Expr::BinaryOp {
        left: operand(left)?,
        op,
        right: operand(right)?,
    })
}

/// `a AND b AND c`; the empty AND is TRUE, the empty OR is FALSE.
fn junction(args: &[PolicyExpr], op: BinaryOperator) -> Result<Expr, RenderError> {
    let Some((first, rest)) = args.split_first() else {
        return Ok(value(Value::Boolean(op == BinaryOperator::And)));
    };
    let mut acc = *operand(first)?;
    for a in rest {
        acc = Expr::BinaryOp {
            left: Box::new(acc),
            op: op.clone(),
            right: operand(a)?,
        };
    }
    Ok(acc)
}

fn compare_op(cmp: CompareOp) -> BinaryOperator {
    match cmp {
        CompareOp::Eq => BinaryOperator::Eq,
        CompareOp::NotEq => BinaryOperator::NotEq,
        CompareOp::Lt => BinaryOperator::Lt,
        CompareOp::LtEq => BinaryOperator::LtEq,
        CompareOp::Gt => BinaryOperator::Gt,
        CompareOp::GtEq => BinaryOperator::GtEq,
    }
}

fn arith_op(arith: ArithOp) -> BinaryOperator {
    match arith {
        ArithOp::Add => BinaryOperator::Plus,
        ArithOp::Subtract => BinaryOperator::Minus,
        ArithOp::Multiply => BinaryOperator::Multiply,
        ArithOp::Divide => BinaryOperator::Divide,
        ArithOp::Modulo => BinaryOperator::Modulo,
    }
}

fn case(branches: &[CaseBranch], otherwise: Option<&PolicyExpr>) -> Result<Expr, RenderError> {
    let mut conditions = Vec::with_capacity(branches.len());
    for b in branches {
        conditions.push(CaseWhen {
            condition: to_sql(&b.when)?,
            result: to_sql(&b.then)?,
        });
    }
    Ok(Expr::Case {
        case_token: AttachedToken::empty(),
        end_token: AttachedToken::empty(),
        operand: None,
        conditions,
        else_result: otherwise.map(operand).transpose()?,
    })
}

/// The tree as a sqlparser expression over `lake_policy_source`.
pub fn to_sql(e: &PolicyExpr) -> Result<Expr, RenderError> {
    if let Some(l) = leaf(e)? {
        return Ok(l);
    }
    match e {
        PolicyExpr::Not { arg } => Ok(Expr::UnaryOp {
            op: UnaryOperator::Not,
            expr: operand(arg)?,
        }),
        PolicyExpr::Negate { arg } => Ok(Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr: operand(arg)?,
        }),
        PolicyExpr::And { args } => junction(args, BinaryOperator::And),
        PolicyExpr::Or { args } => junction(args, BinaryOperator::Or),
        PolicyExpr::Compare { cmp, left, right } => binary(left, compare_op(*cmp), right),
        PolicyExpr::Arith { arith, left, right } => binary(left, arith_op(*arith), right),
        PolicyExpr::In { arg, list, negated } => in_list(arg, list, *negated),
        PolicyExpr::IsNull {
            arg,
            negated: false,
        } => Ok(Expr::IsNull(operand(arg)?)),
        PolicyExpr::IsNull { arg, negated: true } => Ok(Expr::IsNotNull(operand(arg)?)),
        PolicyExpr::Like {
            arg,
            pattern,
            negated,
        } => Ok(Expr::Like {
            negated: *negated,
            any: false,
            expr: operand(arg)?,
            pattern: operand(pattern)?,
            escape_char: None,
        }),
        PolicyExpr::Case {
            branches,
            otherwise,
        } => case(branches, otherwise.as_deref()),
        leaf_node => Err(RenderError(format!("{leaf_node:?}"))),
    }
}

fn in_list(arg: &PolicyExpr, list: &[PolicyExpr], negated: bool) -> Result<Expr, RenderError> {
    let mut items = Vec::with_capacity(list.len());
    for item in list {
        items.push(to_sql(item)?);
    }
    Ok(Expr::InList {
        expr: operand(arg)?,
        list: items,
        negated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn render(tree: serde_json::Value) -> String {
        let e: PolicyExpr = serde_json::from_value(tree).unwrap();
        to_sql(&e).unwrap().to_string()
    }

    #[test]
    fn renders_every_node_as_a_parsed_tree() {
        let region = json!({"op": "column", "name": "region"});
        let eu = json!({"op": "compare", "cmp": "=", "left": region, "right": {"op": "string", "value": "e'u"}});
        let tree =
            json!({"op": "or", "args": [eu, {"op": "is_null", "arg": region, "negated": true}]});
        assert_eq!(
            render(tree),
            r#"(lake_policy_source."region" = 'e''u') OR (lake_policy_source."region" IS NOT NULL)"#
        );
        let mask = json!({"op": "case", "branches": [
            {"when": {"op": "like", "arg": region, "pattern": {"op": "string", "value": "a%"}, "negated": false},
             "then": {"op": "arith", "arith": "*", "left": {"op": "number", "value": "-1.5"}, "right": {"op": "column", "name": "x"}}}
        ], "else": {"op": "null"}});
        assert_eq!(
            render(mask),
            r#"CASE WHEN lake_policy_source."region" LIKE 'a%' THEN -1.5 * lake_policy_source."x" ELSE NULL END"#
        );
        let within = json!({"op": "not", "arg": {"op": "in", "arg": region, "list": [{"op": "string", "value": "a"}], "negated": false}});
        assert_eq!(
            render(within),
            r#"NOT (lake_policy_source."region" IN ('a'))"#
        );
    }

    #[test]
    fn refuses_what_it_cannot_render_safely() {
        for bad in [
            json!({"op": "number", "value": "1; DROP"}),
            json!({"op": "string", "value": "a\\"}),
        ] {
            let e: PolicyExpr = serde_json::from_value(bad).unwrap();
            assert!(to_sql(&e).is_err());
        }
        let unfolded = json!({"op": "current_user"});
        assert!(serde_json::from_value::<PolicyExpr>(unfolded).is_err());
    }
}
