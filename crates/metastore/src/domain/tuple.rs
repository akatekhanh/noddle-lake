//! Relation tuples derived from metastore rows (P-SOT-02): the authorization
//! store holds only what these functions produce.

use uuid::Uuid;

use super::AuthzKind;
use super::principal::principal_id;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RelationTuple {
    pub subject: String,
    pub relation: String,
    pub object: String,
}

impl RelationTuple {
    pub fn new(
        subject: impl Into<String>,
        relation: impl Into<String>,
        object: impl Into<String>,
    ) -> Self {
        RelationTuple {
            subject: subject.into(),
            relation: relation.into(),
            object: object.into(),
        }
    }

    /// `owner` of an object.
    pub fn owner(principal: &str, kind: AuthzKind, id: Uuid) -> Self {
        Self::new(user(principal), "owner", object(kind, id))
    }

    /// `parent` link from a child to its container.
    pub fn parent(child: AuthzKind, child_id: Uuid, parent: AuthzKind, parent_id: Uuid) -> Self {
        Self::new(object(parent, parent_id), "parent", object(child, child_id))
    }

    /// `workspace` link from a workspace object (job, database instance) to
    /// the workspace it lives in.
    pub fn workspace(kind: AuthzKind, id: Uuid, workspace: Uuid) -> Self {
        Self::new(
            object(AuthzKind::Workspace, workspace),
            "workspace",
            object(kind, id),
        )
    }

    /// A direct grant (g_* relation) to a principal.
    pub fn grant(principal: &str, relation: impl Into<String>, kind: AuthzKind, id: Uuid) -> Self {
        Self::new(user(principal), relation, object(kind, id))
    }

    /// The contextual tuple every check carries: `principal` calls from `workspace`.
    pub fn caller(principal: &str, workspace: Uuid) -> Self {
        Self::new(
            user(principal),
            "caller",
            object(AuthzKind::Workspace, workspace),
        )
    }

    /// The marker that makes a catalog isolated (every user is subject to it).
    pub fn isolated(catalog: Uuid) -> Self {
        Self::new("user:*", "isolated", object(AuthzKind::Catalog, catalog))
    }
}

/// `group:<id>#member`: every member of a group, as a tuple subject.
pub fn group_members(group: Uuid) -> String {
    format!("{}#member", object(AuthzKind::Group, group))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TupleOp {
    Write(RelationTuple),
    Delete(RelationTuple),
}

/// Every user (wildcard subject); used for the default workspace's membership.
pub const ANY_USER: &str = "user:*";

/// `user:<uuid>` for a principal name.
pub fn user(principal: &str) -> String {
    format!("user:{}", principal_id(principal))
}

/// `<type>:<uuid>`
pub fn object(kind: AuthzKind, id: Uuid) -> String {
    format!("{}:{id}", kind.as_str())
}

/// Collapse an ordered list of operations to its net effect per tuple, keeping
/// first-seen order, so one atomic write never names a tuple twice.
pub fn net_effect(ops: &[TupleOp]) -> (Vec<RelationTuple>, Vec<RelationTuple>) {
    let mut order: Vec<RelationTuple> = Vec::new();
    let mut last: std::collections::HashMap<RelationTuple, bool> = std::collections::HashMap::new();
    for op in ops {
        let (t, write) = match op {
            TupleOp::Write(t) => (t, true),
            TupleOp::Delete(t) => (t, false),
        };
        if last.insert(t.clone(), write).is_none() {
            order.push(t.clone());
        }
    }
    let (mut writes, mut deletes) = (Vec::new(), Vec::new());
    for t in order {
        if last[&t] {
            writes.push(t)
        } else {
            deletes.push(t)
        }
    }
    (writes, deletes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_operation_wins() {
        let t = RelationTuple::new("user:a", "g_select", "table:x");
        let (w, d) = net_effect(&[TupleOp::Write(t.clone()), TupleOp::Delete(t.clone())]);
        assert!(w.is_empty());
        assert_eq!(d, vec![t.clone()]);
        let (w, d) = net_effect(&[TupleOp::Delete(t.clone()), TupleOp::Write(t.clone())]);
        assert_eq!(w, vec![t]);
        assert!(d.is_empty());
    }
}
