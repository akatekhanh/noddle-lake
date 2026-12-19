//! The object types of the permissions API (business-spec permissions_api,
//! workspace_objects) and the levels of every type: the delegated ones,
//! the three whose ACL lives in `workspace_object_acl` (compute policies,
//! secret scopes and tokens) and the AI endpoints.

use lake_kernel::domain::{AuthzKind, DomainError};

use super::compute::rules::ComputePolicy;
use super::compute::{ComputeSize, Placement};
use super::identity::PolicyRecord;
use super::tenancy::Engine;

/// A `{object_type}` of `/1.0/lake/permissions/{object_type}/{object_id}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectType {
    Jobs,
    Workflows,
    Computes,
    ComputePolicies,
    DatabaseInstances,
    SecretScopes,
    Tokens,
    ServingEndpoints,
    VectorSearchEndpoints,
    /// Phase 15 (workspace_objects dashboard).
    Dashboards,
    /// Phase 16 (workspace_objects qa_space).
    QaSpaces,
}

/// A level and what it allows, lowest first (getObjectPermissionLevels).
pub type LevelDoc = (&'static str, &'static str);

const JOB_LEVELS: [LevelDoc; 4] = [
    ("CAN_VIEW", "See the object, its runs and their output."),
    ("CAN_MANAGE_RUN", "Also trigger, cancel and repair runs."),
    ("CAN_MANAGE", "Also edit it and its permissions."),
    ("IS_OWNER", "Owner; changed only by transferring ownership."),
];
const COMPUTE_LEVELS: [LevelDoc; 4] = [
    ("CAN_USE", "Run jobs or queries on the compute."),
    ("CAN_MONITOR", "Also see its health and query history."),
    (
        "CAN_MANAGE",
        "Also resize, start, stop it and edit its permissions.",
    ),
    ("IS_OWNER", "Owner; changed only by transferring ownership."),
];
const INSTANCE_LEVELS: [LevelDoc; 3] = [
    (
        "CAN_USE",
        "See the instance, its synced tables and change feeds.",
    ),
    (
        "CAN_MANAGE",
        "Also create, refresh and drop them, and edit permissions.",
    ),
    ("IS_OWNER", "Owner; changed only by transferring ownership."),
];
const POLICY_LEVELS: [LevelDoc; 1] = [("CAN_USE", "Create compute under the policy.")];
const SCOPE_LEVELS: [LevelDoc; 3] = [
    ("READ", "Read secrets and list keys."),
    ("WRITE", "Also put and delete secrets."),
    ("MANAGE", "Also change the scope's permissions."),
];
const SERVING_LEVELS: [LevelDoc; 3] = [
    ("CAN_VIEW", "See the endpoint and its usage."),
    (
        "CAN_QUERY",
        "Also call the endpoint through the AI gateway.",
    ),
    ("CAN_MANAGE", "Also edit it and its permissions."),
];
const VECTOR_LEVELS: [LevelDoc; 2] = [
    ("CAN_USE", "Create indexes on the endpoint."),
    ("CAN_MANAGE", "Also delete it and edit its permissions."),
];
const DASHBOARD_LEVELS: [LevelDoc; 5] = [
    (
        "CAN_VIEW",
        "See the published dashboard; its queries run as you.",
    ),
    ("CAN_RUN", "Also see and run the draft."),
    ("CAN_EDIT", "Also change the draft and publish it."),
    (
        "CAN_MANAGE",
        "Also delete the dashboard and edit its permissions.",
    ),
    ("IS_OWNER", "Owner; changed only by transferring ownership."),
];
const QA_SPACE_LEVELS: [LevelDoc; 5] = [
    (
        "CAN_VIEW",
        "See the space, its assets and sample questions.",
    ),
    (
        "CAN_RUN",
        "Also ask questions; answers run as you and conversations stay yours.",
    ),
    (
        "CAN_EDIT",
        "Also change the space, run benchmarks and read feedback.",
    ),
    (
        "CAN_MANAGE",
        "Also delete the space and edit its permissions.",
    ),
    ("IS_OWNER", "Owner; changed only by transferring ownership."),
];
const TOKEN_LEVELS: [LevelDoc; 2] = [
    ("CAN_USE", "Create and use personal access tokens."),
    ("CAN_MANAGE", "List and revoke anyone's tokens."),
];

impl ObjectType {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        Ok(match raw {
            "jobs" => ObjectType::Jobs,
            "workflows" => ObjectType::Workflows,
            "computes" => ObjectType::Computes,
            "compute-policies" => ObjectType::ComputePolicies,
            "database-instances" => ObjectType::DatabaseInstances,
            "secret-scopes" => ObjectType::SecretScopes,
            "tokens" => ObjectType::Tokens,
            "serving-endpoints" => ObjectType::ServingEndpoints,
            "vector-search-endpoints" => ObjectType::VectorSearchEndpoints,
            "dashboards" => ObjectType::Dashboards,
            "qa-spaces" => ObjectType::QaSpaces,
            other => {
                return Err(DomainError::Invalid(format!(
                    "{other} is not an object type of the permissions API"
                )));
            }
        })
    }

    /// The path segment (`inherited_from` prefix).
    pub fn as_str(self) -> &'static str {
        match self {
            ObjectType::Jobs => "jobs",
            ObjectType::Workflows => "workflows",
            ObjectType::Computes => "computes",
            ObjectType::ComputePolicies => "compute-policies",
            ObjectType::DatabaseInstances => "database-instances",
            ObjectType::SecretScopes => "secret-scopes",
            ObjectType::Tokens => "tokens",
            ObjectType::ServingEndpoints => "serving-endpoints",
            ObjectType::VectorSearchEndpoints => "vector-search-endpoints",
            ObjectType::Dashboards => "dashboards",
            ObjectType::QaSpaces => "qa-spaces",
        }
    }

    /// The type's levels, lowest first.
    pub fn levels(self) -> &'static [LevelDoc] {
        match self {
            ObjectType::Jobs | ObjectType::Workflows => &JOB_LEVELS,
            ObjectType::Computes => &COMPUTE_LEVELS,
            ObjectType::DatabaseInstances => &INSTANCE_LEVELS,
            ObjectType::ComputePolicies => &POLICY_LEVELS,
            ObjectType::SecretScopes => &SCOPE_LEVELS,
            ObjectType::Tokens => &TOKEN_LEVELS,
            ObjectType::ServingEndpoints => &SERVING_LEVELS,
            ObjectType::VectorSearchEndpoints => &VECTOR_LEVELS,
            ObjectType::Dashboards => &DASHBOARD_LEVELS,
            ObjectType::QaSpaces => &QA_SPACE_LEVELS,
        }
    }

    /// The level that edits the ACL (inherited by workspace admins).
    pub fn manage_level(self) -> &'static str {
        match self {
            ObjectType::SecretScopes => "MANAGE",
            ObjectType::ComputePolicies => "CAN_USE",
            _ => "CAN_MANAGE",
        }
    }

    /// The authorization type of a type whose ACL is a workspace_object_acl
    /// row (None for the types that keep their own ACL).
    pub fn own_acl(self) -> Option<AuthzKind> {
        match self {
            ObjectType::ComputePolicies => Some(AuthzKind::ComputePolicy),
            ObjectType::SecretScopes => Some(AuthzKind::SecretScope),
            ObjectType::Tokens => Some(AuthzKind::Tokens),
            _ => None,
        }
    }

    /// `level`, normalized, when it is one of the type's (IS_OWNER excluded:
    /// it changes only by an ownership transfer).
    pub fn grantable(self, level: &str) -> Result<&'static str, DomainError> {
        let norm = level.trim().replace(' ', "_").to_ascii_uppercase();
        self.levels()
            .iter()
            .map(|(l, _)| *l)
            .find(|l| *l == norm && *l != "IS_OWNER")
            .ok_or_else(|| {
                DomainError::Invalid(format!(
                    "{level} is not a level of {} (IS_OWNER changes by transferring ownership)",
                    self.as_str()
                ))
            })
    }
}

/// The stored relation of a level on compute_policy, secret_scope or tokens.
pub fn grant_relation(level: &str) -> String {
    format!("g_{}", level.to_ascii_lowercase())
}

/// The effective relation of a level on compute_policy, secret_scope or
/// tokens (relation_of).
pub fn check_relation(kind: AuthzKind, level: &str) -> Option<String> {
    let t = match kind {
        AuthzKind::ComputePolicy => ObjectType::ComputePolicies,
        AuthzKind::SecretScope => ObjectType::SecretScopes,
        AuthzKind::Tokens => ObjectType::Tokens,
        _ => return None,
    };
    let level = t.grantable(level).ok()?.to_ascii_lowercase();
    let level = level.strip_prefix("can_").unwrap_or(&level);
    Some(format!("can_{level}"))
}

/// What a compute asks of a policy (createCompute, or a resize).
#[derive(Clone, Copy, Debug)]
pub struct PolicyAsk {
    pub engine: Engine,
    pub placement: Placement,
    pub size: Option<ComputeSize>,
    pub max_workers: i32,
    pub auto_stop_minutes: i32,
}

/// A compute policy's request after validation; INVALID_PARAMETER_VALUE
/// text on a bad field.
pub fn check_policy(p: &PolicyRecord) -> Result<(), DomainError> {
    let bad = |m: String| Err(DomainError::Invalid(m));
    if p.name.trim().is_empty() || p.name.len() > 100 {
        return bad("a compute policy needs a name of 1 to 100 characters".into());
    }
    for e in &p.engines {
        Engine::parse(e)?;
    }
    for s in &p.sizes {
        ComputeSize::parse(s)?;
    }
    if p.max_workers.is_some_and(|m| m < 1) {
        return bad("max_workers must be 1 or more".into());
    }
    if p.max_auto_stop_minutes.is_some_and(|m| m < 0) {
        return bad("max_auto_stop_minutes must be 0 or more".into());
    }
    Ok(())
}

/// The size and worker limits of a policy, for rules::validate.
pub fn limits(p: &PolicyRecord) -> ComputePolicy {
    let base = ComputePolicy::default();
    let sizes: Vec<ComputeSize> = p
        .sizes
        .iter()
        .filter_map(|s| ComputeSize::parse(s).ok())
        .collect();
    ComputePolicy {
        allowed_sizes: if sizes.is_empty() {
            base.allowed_sizes
        } else {
            sizes
        },
        max_workers: p
            .max_workers
            .and_then(|m| i32::try_from(m).ok())
            .unwrap_or(base.max_workers),
        serverless_allowed: p.allow_serverless,
        members_may_create: true,
    }
}

/// Why `ask` falls outside policy `p`, or None when it fits.
pub fn misfit(p: &PolicyRecord, ask: &PolicyAsk) -> Option<String> {
    if !p.engines.is_empty() && !p.engines.iter().any(|e| e == ask.engine.as_str()) {
        return Some(format!(
            "engine {} is not allowed by policy {}",
            ask.engine.as_str(),
            p.name
        ));
    }
    if ask.placement == Placement::Serverless && !p.allow_serverless {
        return Some(format!("serverless is not allowed by policy {}", p.name));
    }
    if let Some(max) = p.max_auto_stop_minutes
        && (ask.auto_stop_minutes == 0 || i64::from(ask.auto_stop_minutes) > max)
    {
        return Some(format!(
            "auto_stop_minutes must be between 1 and {max} under policy {}",
            p.name
        ));
    }
    let l = limits(p);
    if let Some(size) = ask.size
        && !l.allowed_sizes.contains(&size)
    {
        return Some(format!(
            "size {} is not allowed by policy {}",
            size.as_str(),
            p.name
        ));
    }
    if ask.max_workers > l.max_workers {
        return Some(format!(
            "max_workers must be at most {} under policy {}",
            l.max_workers, p.name
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_map_to_the_model() {
        assert_eq!(
            check_relation(AuthzKind::SecretScope, "write").as_deref(),
            Some("can_write")
        );
        assert_eq!(
            check_relation(AuthzKind::Tokens, "CAN_MANAGE").as_deref(),
            Some("can_manage")
        );
        assert_eq!(check_relation(AuthzKind::ComputePolicy, "CAN_MANAGE"), None);
        assert_eq!(grant_relation("CAN_USE"), "g_can_use");
        assert!(ObjectType::Jobs.grantable("IS_OWNER").is_err());
        assert_eq!(
            ObjectType::parse("compute-policies").unwrap().as_str(),
            "compute-policies"
        );
    }

    #[test]
    fn a_policy_bounds_engine_serverless_auto_stop_size_and_workers() {
        let p = PolicyRecord {
            id: uuid::Uuid::nil(),
            workspace_id: uuid::Uuid::nil(),
            name: "small".into(),
            engines: vec!["duckdb".into()],
            sizes: vec!["X-Small".into()],
            max_workers: Some(2),
            allow_serverless: false,
            max_auto_stop_minutes: Some(60),
        };
        assert!(check_policy(&p).is_ok());
        let ok = PolicyAsk {
            engine: Engine::Duckdb,
            placement: Placement::Classic,
            size: Some(ComputeSize::XSmall),
            max_workers: 2,
            auto_stop_minutes: 30,
        };
        assert_eq!(misfit(&p, &ok), None);
        let outside = [
            PolicyAsk {
                engine: Engine::Spark,
                ..ok
            },
            PolicyAsk {
                placement: Placement::Serverless,
                ..ok
            },
            PolicyAsk {
                auto_stop_minutes: 0,
                ..ok
            },
            PolicyAsk {
                size: Some(ComputeSize::Large),
                ..ok
            },
            PolicyAsk {
                max_workers: 3,
                ..ok
            },
        ];
        for ask in &outside {
            assert!(misfit(&p, ask).is_some(), "{ask:?}");
        }
        assert_eq!(limits(&p).max_workers, 2);
    }
}
