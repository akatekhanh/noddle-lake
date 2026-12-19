//! Object types of the authorization model and the relation tuples derived
//! from metastore rows (P-SOT-02): the authorization store holds only what
//! these functions produce.

use uuid::Uuid;

use super::principal::principal_id;

/// Object types in the authorization model: securables plus workspace objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuthzKind {
    Account,
    Workspace,
    Group,
    Metastore,
    Catalog,
    Schema,
    Table,
    Job,
    DatabaseInstance,
    /// The platform (admin_scopes platform): checked against configuration,
    /// never sent to an authorization store (platform admins hold no
    /// relation in any account).
    Platform,
    /// A compute (workspace_objects compute).
    Compute,
    /// A workflow (workspace_objects workflow).
    Workflow,
    /// Phase 9 securables (business-spec securables).
    Volume,
    Function,
    RegisteredModel,
    StorageCredential,
    ExternalLocation,
    Connection,
    ServiceCredential,
    MaterializedView,
    /// A service principal (admin_scopes service_principal).
    ServicePrincipal,
    /// Phase 9 workspace objects (business-spec workspace_objects).
    ComputePolicy,
    SecretScope,
    /// The one `tokens` object of a workspace (its id is the workspace's).
    Tokens,
    /// Phase 10 workspace objects (business-spec workspace_objects).
    ServingEndpoint,
    VectorSearchEndpoint,
    /// Phase 15 workspace object (business-spec workspace_objects dashboard).
    Dashboard,
    /// Phase 16 workspace object (business-spec workspace_objects qa_space).
    QaSpace,
}

impl AuthzKind {
    pub const ALL: [AuthzKind; 28] = [
        AuthzKind::Account,
        AuthzKind::Workspace,
        AuthzKind::Group,
        AuthzKind::Metastore,
        AuthzKind::Catalog,
        AuthzKind::Schema,
        AuthzKind::Table,
        AuthzKind::Job,
        AuthzKind::DatabaseInstance,
        AuthzKind::Platform,
        AuthzKind::Compute,
        AuthzKind::Workflow,
        AuthzKind::Volume,
        AuthzKind::Function,
        AuthzKind::RegisteredModel,
        AuthzKind::StorageCredential,
        AuthzKind::ExternalLocation,
        AuthzKind::Connection,
        AuthzKind::ServiceCredential,
        AuthzKind::MaterializedView,
        AuthzKind::ServicePrincipal,
        AuthzKind::ComputePolicy,
        AuthzKind::SecretScope,
        AuthzKind::Tokens,
        AuthzKind::ServingEndpoint,
        AuthzKind::VectorSearchEndpoint,
        AuthzKind::Dashboard,
        AuthzKind::QaSpace,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AuthzKind::Account => "account",
            AuthzKind::Workspace => "workspace",
            AuthzKind::Group => "group",
            AuthzKind::Metastore => "metastore",
            AuthzKind::Catalog => "catalog",
            AuthzKind::Schema => "schema",
            AuthzKind::Table => "table",
            AuthzKind::Job => "job",
            AuthzKind::DatabaseInstance => "database_instance",
            AuthzKind::Compute => "compute",
            AuthzKind::Platform => "platform",
            AuthzKind::Workflow => "workflow",
            AuthzKind::Volume => "volume",
            AuthzKind::Function => "function",
            AuthzKind::RegisteredModel => "registered_model",
            AuthzKind::StorageCredential => "storage_credential",
            AuthzKind::ExternalLocation => "external_location",
            AuthzKind::Connection => "connection",
            AuthzKind::ServiceCredential => "service_credential",
            AuthzKind::MaterializedView => "materialized_view",
            AuthzKind::ServicePrincipal => "service_principal",
            AuthzKind::ComputePolicy => "compute_policy",
            AuthzKind::SecretScope => "secret_scope",
            AuthzKind::Tokens => "tokens",
            AuthzKind::ServingEndpoint => "serving_endpoint",
            AuthzKind::VectorSearchEndpoint => "vector_search_endpoint",
            AuthzKind::Dashboard => "dashboard",
            AuthzKind::QaSpace => "qa_space",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        AuthzKind::ALL.into_iter().find(|k| k.as_str() == raw)
    }

    /// Admin-scope types, whose checks name admin_scopes levels.
    pub fn is_admin_scope(self) -> bool {
        matches!(
            self,
            AuthzKind::Account
                | AuthzKind::Workspace
                | AuthzKind::Group
                | AuthzKind::ServicePrincipal
        )
    }
}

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
