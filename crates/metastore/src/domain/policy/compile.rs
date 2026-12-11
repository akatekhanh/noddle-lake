//! Compile a policy for one principal: current_user() and group membership
//! become literals (read from the directory by the caller of `compile`,
//! never from a token), then constants are folded with SQL three-valued
//! logic. A row filter that folds to TRUE, or a mask that folds to its bare
//! column, is inert for that principal.

use std::collections::BTreeSet;

use super::expr::{ArithOp, CaseBranch, CompareOp, PolicyExpr};
use super::parse::negate;

/// Who a policy is compiled for.
#[derive(Clone, Copy, Debug)]
pub struct Identity<'a> {
    /// The principal's name, what current_user() returns.
    pub name: &'a str,
    /// The groups, among those the policy names, the principal belongs to.
    pub groups: &'a BTreeSet<String>,
}

/// The compiled tree: no current_user(), no group test, constants folded.
pub fn compile(e: &PolicyExpr, who: &Identity<'_>) -> PolicyExpr {
    let c = |x: &PolicyExpr| compile(x, who);
    match e {
        PolicyExpr::CurrentUser => PolicyExpr::text(who.name),
        PolicyExpr::IsAccountGroupMember { group } => {
            PolicyExpr::boolean(who.groups.contains(group))
        }
        PolicyExpr::Not { arg } => not(c(arg)),
        PolicyExpr::And { args } => and(args.iter().map(c).collect()),
        PolicyExpr::Or { args } => or(args.iter().map(c).collect()),
        PolicyExpr::Compare { cmp, left, right } => compare(*cmp, c(left), c(right)),
        PolicyExpr::Arith { arith, left, right } => arithmetic(*arith, c(left), c(right)),
        PolicyExpr::Negate { arg } => negate(c(arg)),
        PolicyExpr::In { arg, list, negated } => {
            in_list(c(arg), list.iter().map(c).collect(), *negated)
        }
        PolicyExpr::IsNull { arg, negated } => is_null(c(arg), *negated),
        PolicyExpr::Like {
            arg,
            pattern,
            negated,
        } => like(c(arg), c(pattern), *negated),
        PolicyExpr::Case {
            branches,
            otherwise,
        } => {
            let compiled = branches
                .iter()
                .map(|b| CaseBranch {
                    when: c(&b.when),
                    then: c(&b.then),
                })
                .collect();
            case(compiled, otherwise.as_deref().map(c))
        }
        leaf => leaf.clone(),
    }
}

/// A row filter is inert when it admits every row.
pub fn is_inert_filter(compiled: &PolicyExpr) -> bool {
    *compiled == PolicyExpr::boolean(true)
}

/// A mask is inert when it returns the column unchanged.
pub fn is_inert_mask(compiled: &PolicyExpr, column: &str) -> bool {
    matches!(compiled, PolicyExpr::Column { name } if name == column)
}

/// A literal as a value the folding can reason about.
enum Literal<'a> {
    Null,
    Bool(bool),
    Number(f64),
    Text(&'a str),
}

fn literal(e: &PolicyExpr) -> Option<Literal<'_>> {
    match e {
        PolicyExpr::Null => Some(Literal::Null),
        PolicyExpr::Boolean { value } => Some(Literal::Bool(*value)),
        PolicyExpr::Number { value } => value.parse().ok().map(Literal::Number),
        PolicyExpr::Text { value } => Some(Literal::Text(value)),
        _ => None,
    }
}

/// left <cmp> right over two literals: Some(None) is SQL NULL, None is "cannot tell".
fn evaluate(cmp: CompareOp, left: &PolicyExpr, right: &PolicyExpr) -> Option<Option<bool>> {
    let ordering = match (literal(left)?, literal(right)?) {
        (Literal::Null, _) | (_, Literal::Null) => return Some(None),
        (Literal::Bool(a), Literal::Bool(b)) => a.cmp(&b),
        (Literal::Number(a), Literal::Number(b)) => a.partial_cmp(&b)?,
        (Literal::Text(a), Literal::Text(b)) => a.cmp(b),
        _ => return None,
    };
    Some(Some(cmp.holds(ordering)))
}

fn truth(value: Option<bool>) -> PolicyExpr {
    value.map_or(PolicyExpr::Null, PolicyExpr::boolean)
}

fn not(arg: PolicyExpr) -> PolicyExpr {
    match arg {
        PolicyExpr::Boolean { value } => PolicyExpr::boolean(!value),
        PolicyExpr::Null => PolicyExpr::Null,
        other => PolicyExpr::Not {
            arg: Box::new(other),
        },
    }
}

/// AND / OR: `absorbing` decides the result (FALSE for AND), `identity` drops out.
fn junction(args: Vec<PolicyExpr>, is_and: bool) -> PolicyExpr {
    let (absorbing, identity) = (PolicyExpr::boolean(!is_and), PolicyExpr::boolean(is_and));
    let mut kept = Vec::new();
    for a in args {
        match a {
            x if x == absorbing => return absorbing,
            x if x == identity => {}
            PolicyExpr::And { args: inner } if is_and => kept.extend(inner),
            PolicyExpr::Or { args: inner } if !is_and => kept.extend(inner),
            other => kept.push(other),
        }
    }
    match kept.len() {
        0 => identity,
        1 => kept.remove(0),
        _ if is_and => PolicyExpr::And { args: kept },
        _ => PolicyExpr::Or { args: kept },
    }
}

fn and(args: Vec<PolicyExpr>) -> PolicyExpr {
    junction(args, true)
}

fn or(args: Vec<PolicyExpr>) -> PolicyExpr {
    junction(args, false)
}

fn compare(cmp: CompareOp, left: PolicyExpr, right: PolicyExpr) -> PolicyExpr {
    match evaluate(cmp, &left, &right) {
        Some(value) => truth(value),
        None => PolicyExpr::Compare {
            cmp,
            left: Box::new(left),
            right: Box::new(right),
        },
    }
}

/// Integer +, - and * fold; anything else is left to the engine, whose
/// division and overflow rules differ.
fn arithmetic(arith: ArithOp, left: PolicyExpr, right: PolicyExpr) -> PolicyExpr {
    if left == PolicyExpr::Null || right == PolicyExpr::Null {
        return PolicyExpr::Null;
    }
    let integer = |e: &PolicyExpr| match e {
        PolicyExpr::Number { value } => value.parse::<i64>().ok(),
        _ => None,
    };
    let folded = match (integer(&left), integer(&right), arith) {
        (Some(a), Some(b), ArithOp::Add) => a.checked_add(b),
        (Some(a), Some(b), ArithOp::Subtract) => a.checked_sub(b),
        (Some(a), Some(b), ArithOp::Multiply) => a.checked_mul(b),
        _ => None,
    };
    match folded {
        Some(n) => PolicyExpr::Number {
            value: n.to_string(),
        },
        None => PolicyExpr::Arith {
            arith,
            left: Box::new(left),
            right: Box::new(right),
        },
    }
}

fn in_list(arg: PolicyExpr, list: Vec<PolicyExpr>, negated: bool) -> PolicyExpr {
    let mut outcome = Some(Some(false));
    for item in &list {
        outcome = match (outcome, evaluate(CompareOp::Eq, &arg, item)) {
            (_, None) | (None, _) => None,
            (_, Some(Some(true))) => {
                outcome = Some(Some(true));
                break;
            }
            (Some(Some(found)), Some(Some(false))) => Some(Some(found)),
            (Some(_), Some(_)) => Some(None),
        };
    }
    match outcome {
        Some(value) => truth(value.map(|found| found != negated)),
        None => PolicyExpr::In {
            arg: Box::new(arg),
            list,
            negated,
        },
    }
}

fn is_null(arg: PolicyExpr, negated: bool) -> PolicyExpr {
    match arg {
        PolicyExpr::Null => PolicyExpr::boolean(!negated),
        lit if lit.is_literal() => PolicyExpr::boolean(negated),
        other => PolicyExpr::IsNull {
            arg: Box::new(other),
            negated,
        },
    }
}

fn like(arg: PolicyExpr, pattern: PolicyExpr, negated: bool) -> PolicyExpr {
    match (&arg, &pattern) {
        (PolicyExpr::Null, _) | (_, PolicyExpr::Null) => PolicyExpr::Null,
        (PolicyExpr::Text { value }, PolicyExpr::Text { value: p }) => {
            PolicyExpr::boolean(like_matches(value, p) != negated)
        }
        _ => PolicyExpr::Like {
            arg: Box::new(arg),
            pattern: Box::new(pattern),
            negated,
        },
    }
}

/// SQL LIKE without an escape character: `%` any run, `_` any one character.
pub fn like_matches(text: &str, pattern: &str) -> bool {
    let (t, p): (Vec<char>, Vec<char>) = (text.chars().collect(), pattern.chars().collect());
    let (mut ti, mut pi) = (0, 0);
    let mut resume: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '_' || p[pi] == t[ti]) {
            ti += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == '%' {
            resume = Some((pi, ti));
            pi += 1;
        } else if let Some((star, matched)) = resume {
            pi = star + 1;
            ti = matched + 1;
            resume = Some((star, matched + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '%')
}

/// Drop branches that can never match; a branch that always matches ends the CASE.
fn case(branches: Vec<CaseBranch>, otherwise: Option<PolicyExpr>) -> PolicyExpr {
    let mut kept: Vec<CaseBranch> = Vec::new();
    let mut otherwise = otherwise;
    for b in branches {
        match b.when {
            PolicyExpr::Boolean { value: true } => {
                otherwise = Some(b.then);
                break;
            }
            PolicyExpr::Boolean { value: false } | PolicyExpr::Null => {}
            _ => kept.push(b),
        }
    }
    if kept.is_empty() {
        return otherwise.unwrap_or(PolicyExpr::Null);
    }
    PolicyExpr::Case {
        branches: kept,
        otherwise: otherwise.map(Box::new),
    }
}

#[cfg(test)]
mod tests {
    use super::super::columns::{ColumnType, TableColumns};
    use super::super::parse::parse_expression;
    use super::*;

    fn cols() -> TableColumns {
        TableColumns::new(vec![
            ("id".into(), ColumnType::Number),
            ("region".into(), ColumnType::Text),
            ("email".into(), ColumnType::Text),
        ])
    }

    fn compiled(sql: &str, name: &str, groups: &[&str]) -> PolicyExpr {
        let groups: BTreeSet<String> = groups.iter().map(|g| g.to_string()).collect();
        let who = Identity {
            name,
            groups: &groups,
        };
        compile(&parse_expression(sql, &cols()).unwrap(), &who)
    }

    fn parsed(sql: &str) -> PolicyExpr {
        parse_expression(sql, &cols()).unwrap()
    }

    // covers("AC-POL-01")
    #[test]
    fn folds_identity_and_constants() {
        let filter = "is_account_group_member('admins') OR region = 'eu' OR (region = 'apac' AND current_user() = 'ann')";
        assert_eq!(
            compiled(filter, "bob", &["admins"]),
            PolicyExpr::boolean(true)
        );
        assert_eq!(compiled(filter, "bob", &[]), parsed("region = 'eu'"));
        assert_eq!(
            compiled(filter, "ann", &[]),
            parsed("region = 'eu' OR region = 'apac'")
        );
        assert_eq!(
            compiled("1 + 2 * 3 = 7", "x", &[]),
            PolicyExpr::boolean(true)
        );
        assert_eq!(compiled("NULL = 1 OR FALSE", "x", &[]), PolicyExpr::Null);
        assert_eq!(compiled("'a' IN ('b', NULL)", "x", &[]), PolicyExpr::Null);
        assert_eq!(
            compiled("'a' NOT IN ('b', 'c')", "x", &[]),
            PolicyExpr::boolean(true)
        );
        assert_eq!(
            compiled("current_user() LIKE 'a_n%'", "anna", &[]),
            PolicyExpr::boolean(true)
        );
        assert_eq!(
            compiled("NULL IS NULL AND 1 IS NOT NULL", "x", &[]),
            PolicyExpr::boolean(true)
        );
        assert_eq!(compiled("NOT (id > 1)", "x", &[]), parsed("NOT (id > 1)"));
    }

    // covers("AC-POL-03")
    #[test]
    fn detects_inert_policies() {
        let mask = "CASE WHEN is_account_group_member('hr') THEN email WHEN id < 0 THEN NULL ELSE '***' END";
        assert!(is_inert_mask(&compiled(mask, "x", &["hr"]), "email"));
        let other = compiled(mask, "x", &[]);
        assert!(!is_inert_mask(&other, "email"));
        assert_eq!(other, parsed("CASE WHEN id < 0 THEN NULL ELSE '***' END"));
        assert!(!is_inert_mask(&compiled("email", "x", &[]), "region"));
        assert!(is_inert_filter(&compiled(
            "current_user() = 'ann'",
            "ann",
            &[]
        )));
        assert!(!is_inert_filter(&compiled(
            "current_user() = 'ann'",
            "bob",
            &[]
        )));
        assert!(!is_inert_filter(&compiled("NULL", "x", &[])));
        assert_eq!(
            compiled("CASE WHEN FALSE THEN email END", "x", &[]),
            PolicyExpr::Null
        );
    }

    #[test]
    fn like_follows_sql() {
        assert!(like_matches("alice@example.com", "%@example.com"));
        assert!(like_matches("abc", "a_c"));
        assert!(like_matches("", "%"));
        assert!(!like_matches("abc", "a_"));
        assert!(!like_matches("abc", "%d%"));
        assert!(like_matches("aXbXc", "a%b%c"));
    }
}
