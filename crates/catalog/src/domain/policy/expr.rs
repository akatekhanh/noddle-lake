//! The policy expression tree. The policy layer stores it (parsed from the SQL
//! text a MANAGE holder wrote) and, compiled for one principal, hands it to
//! the query gateway through resolvePolicies
//! (contracts/openapi.yaml#/components/schemas/PolicyExpression). It is
//! dialect-neutral: an engine renders it as a parsed tree, never as text.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

impl CompareOp {
    /// Whether `ordering` (left compared with right) satisfies the operator.
    pub fn holds(self, ordering: std::cmp::Ordering) -> bool {
        use std::cmp::Ordering::{Equal, Greater, Less};
        match self {
            CompareOp::Eq => ordering == Equal,
            CompareOp::NotEq => ordering != Equal,
            CompareOp::Lt => ordering == Less,
            CompareOp::LtEq => ordering != Greater,
            CompareOp::Gt => ordering == Greater,
            CompareOp::GtEq => ordering != Less,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// One `WHEN <when> THEN <then>` of a searched CASE.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaseBranch {
    pub when: PolicyExpr,
    pub then: PolicyExpr,
}

/// A node of the tree; JSON objects tagged by `op`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PolicyExpr {
    /// A column of the policy's own table.
    Column {
        name: String,
    },
    Null,
    Boolean {
        value: bool,
    },
    /// Decimal text, e.g. "-12", "0.5", "1e3".
    Number {
        value: String,
    },
    #[serde(rename = "string")]
    Text {
        value: String,
    },
    /// current_user(); never in a compiled tree.
    CurrentUser,
    /// is_account_group_member('<group>'); never in a compiled tree.
    IsAccountGroupMember {
        group: String,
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
    /// A searched CASE (`CASE x WHEN ...` is turned into comparisons when parsed).
    Case {
        branches: Vec<CaseBranch>,
        #[serde(rename = "else")]
        otherwise: Option<Box<PolicyExpr>>,
    },
}

impl PolicyExpr {
    /// The direct children of this node.
    pub fn children(&self) -> Vec<&PolicyExpr> {
        match self {
            PolicyExpr::Not { arg } | PolicyExpr::Negate { arg } => vec![arg.as_ref()],
            PolicyExpr::IsNull { arg, .. } => vec![arg.as_ref()],
            PolicyExpr::And { args } | PolicyExpr::Or { args } => args.iter().collect(),
            PolicyExpr::Compare { left, right, .. } | PolicyExpr::Arith { left, right, .. } => {
                vec![left.as_ref(), right.as_ref()]
            }
            PolicyExpr::Like { arg, pattern, .. } => vec![arg.as_ref(), pattern.as_ref()],
            PolicyExpr::In { arg, list, .. } => {
                let mut all = vec![arg.as_ref()];
                all.extend(list.iter());
                all
            }
            PolicyExpr::Case {
                branches,
                otherwise,
            } => {
                let mut all = Vec::new();
                for b in branches {
                    all.push(&b.when);
                    all.push(&b.then);
                }
                all.extend(otherwise.as_deref());
                all
            }
            _ => vec![],
        }
    }

    /// Group names the expression asks about with is_account_group_member().
    pub fn groups(&self) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut stack = vec![self];
        while let Some(node) = stack.pop() {
            if let PolicyExpr::IsAccountGroupMember { group } = node {
                found.insert(group.clone());
            }
            stack.extend(node.children());
        }
        found
    }

    /// Whether the node is a literal (no column, no function).
    pub fn is_literal(&self) -> bool {
        matches!(
            self,
            PolicyExpr::Null
                | PolicyExpr::Boolean { .. }
                | PolicyExpr::Number { .. }
                | PolicyExpr::Text { .. }
        )
    }

    pub fn boolean(value: bool) -> Self {
        PolicyExpr::Boolean { value }
    }

    pub fn text(value: impl Into<String>) -> Self {
        PolicyExpr::Text {
            value: value.into(),
        }
    }

    pub fn column(name: impl Into<String>) -> Self {
        PolicyExpr::Column { name: name.into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_as_the_openapi_tree() {
        let e = PolicyExpr::Compare {
            cmp: CompareOp::Eq,
            left: Box::new(PolicyExpr::column("region")),
            right: Box::new(PolicyExpr::text("eu")),
        };
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            json!({"op": "compare", "cmp": "=",
                   "left": {"op": "column", "name": "region"},
                   "right": {"op": "string", "value": "eu"}})
        );
        let c = PolicyExpr::Case {
            branches: vec![CaseBranch {
                when: PolicyExpr::boolean(true),
                then: PolicyExpr::Null,
            }],
            otherwise: None,
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["else"], json!(null));
        assert_eq!(v["branches"][0]["then"], json!({"op": "null"}));
        assert_eq!(serde_json::from_value::<PolicyExpr>(v).unwrap(), c);
    }
}
