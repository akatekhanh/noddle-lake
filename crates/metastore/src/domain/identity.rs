//! Phase-9 identities (business-spec identity_objects, entitlements,
//! permissions_api): account users and service principals, client secrets,
//! roles on groups and service principals, workspace assignments with
//! entitlements, personal access tokens, compute policies and secret scopes.
//! Secrets (client secrets, token values, secret values) are never stored:
//! only their SHA-256 hashes, and secret values only in the data plane.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use lake_kernel::domain::{AdminLevel, DomainError};

/// Days a client secret lives unless the request says otherwise.
pub const SECRET_LIFETIME_DAYS: i64 = 730;
/// Longest lifetime of an issued OAuth access token.
pub const ACCESS_TOKEN_SECS: i64 = 3600;
/// Longest lifetime of a personal access token (createToken maximum).
pub const MAX_PAT_SECS: i64 = 7_776_000;

/// What a principal may do in a workspace (business-spec entitlements).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Entitlement {
    #[serde(rename = "WORKSPACE_ACCESS")]
    WorkspaceAccess,
    #[serde(rename = "SQL_ACCESS")]
    SqlAccess,
    #[serde(rename = "CONSUMER_ACCESS")]
    ConsumerAccess,
    #[serde(rename = "ALLOW_COMPUTE_CREATE")]
    AllowComputeCreate,
    /// Not an entitlement of the list: an assignment carrying it makes the
    /// principal a WORKSPACE_ADMIN, who holds every entitlement.
    #[serde(rename = "WORKSPACE_ADMIN")]
    WorkspaceAdmin,
}

impl Entitlement {
    pub const ALL: [Entitlement; 5] = [
        Entitlement::WorkspaceAccess,
        Entitlement::SqlAccess,
        Entitlement::ConsumerAccess,
        Entitlement::AllowComputeCreate,
        Entitlement::WorkspaceAdmin,
    ];
    /// The entitlements that let a principal use a workspace at all.
    pub const ACCESS: [Entitlement; 3] = [
        Entitlement::WorkspaceAccess,
        Entitlement::SqlAccess,
        Entitlement::ConsumerAccess,
    ];
    /// What a new assignment gets when the request names none.
    pub const DEFAULT: [Entitlement; 2] = [Entitlement::WorkspaceAccess, Entitlement::SqlAccess];

    pub fn as_str(self) -> &'static str {
        match self {
            Entitlement::WorkspaceAccess => "WORKSPACE_ACCESS",
            Entitlement::SqlAccess => "SQL_ACCESS",
            Entitlement::ConsumerAccess => "CONSUMER_ACCESS",
            Entitlement::AllowComputeCreate => "ALLOW_COMPUTE_CREATE",
            Entitlement::WorkspaceAdmin => "WORKSPACE_ADMIN",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        Entitlement::ALL
            .into_iter()
            .find(|e| e.as_str() == raw)
            .ok_or_else(|| DomainError::Invalid(format!("{raw} is not an entitlement")))
    }
}

/// The entitlements a principal holds, direct and through groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entitlements(pub Vec<Entitlement>);

impl Entitlements {
    /// Whether `e` is held; a WORKSPACE_ADMIN holds every entitlement.
    pub fn holds(&self, e: Entitlement) -> bool {
        self.0.contains(&e) || self.0.contains(&Entitlement::WorkspaceAdmin)
    }

    /// Whether any access entitlement is held (entitlements.rules[0]).
    pub fn may_use_workspace(&self) -> bool {
        Entitlement::ACCESS.iter().any(|e| self.holds(*e))
    }
}

/// What an operation needs beyond membership (the gate's mapping).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaNeed {
    /// Any access entitlement (catalog, identity, workspaces, permissions).
    AnyAccess,
    /// Data engineering: jobs, workflows, computes, OLTP.
    WorkspaceAccess,
    /// The SQL editor, warehouses and query history.
    SqlAccess,
    /// Either WORKSPACE_ACCESS or SQL_ACCESS (serving marts, reading computes).
    WorkspaceOrSql,
    /// createCompute: ALLOW_COMPUTE_CREATE (WORKSPACE_ADMINs hold it).
    ComputeCreate,
}

/// AI operations a CONSUMER_ACCESS holder may call (entitlements.rules[3]):
/// listing and reading serving endpoints and vector indexes and querying
/// them (the AI playground); the grants (CAN_QUERY, CAN_USE, SELECT) still
/// decide what they reach. Every other AI operation creates or changes an
/// AI object.
fn ai_read(operation: &str) -> bool {
    ["list", "get", "query"]
        .iter()
        .any(|p| operation.starts_with(p))
        || matches!(operation, "createChatCompletion" | "createEmbeddings")
}

impl AreaNeed {
    /// The area an operation's first openapi tag belongs to; createCompute
    /// needs ALLOW_COMPUTE_CREATE on top of WORKSPACE_ACCESS. AI reads and
    /// queries need any access entitlement, AI changes WORKSPACE_ACCESS.
    /// createDataToken needs any access entitlement: the data token is how
    /// the AI playground reaches the gateways, which check the token
    /// holder's grants. listComputes and getCompute admit SQL_ACCESS too:
    /// the SQL editor lists warehouses through them, and the compute
    /// service shows a SQL_ACCESS-only caller sql_warehouse computes only.
    pub fn of(operation: &str, tag: &str) -> AreaNeed {
        if operation == "createCompute" {
            return AreaNeed::ComputeCreate;
        }
        if operation == "createDataToken" {
            return AreaNeed::AnyAccess;
        }
        if matches!(operation, "listComputes" | "getCompute") {
            return AreaNeed::WorkspaceOrSql;
        }
        match tag {
            "jobs" | "workflows" | "compute" | "oltp" => AreaNeed::WorkspaceAccess,
            "ai" if !ai_read(operation) => AreaNeed::WorkspaceAccess,
            "warehouse" | "insights" => AreaNeed::SqlAccess,
            "serving" => AreaNeed::WorkspaceOrSql,
            // Phase 15: viewing a dashboard is consumption; authoring is SQL work.
            "dashboards" if !matches!(operation, "listDashboards" | "getDashboard") => {
                AreaNeed::WorkspaceOrSql
            }
            // Phase 16: viewing a Q&A space is consumption; curating is SQL work.
            "qa_spaces" if !matches!(operation, "listQaSpaces" | "getQaSpace") => {
                AreaNeed::WorkspaceOrSql
            }
            _ => AreaNeed::AnyAccess,
        }
    }

    pub fn allowed(self, held: &Entitlements) -> bool {
        match self {
            AreaNeed::AnyAccess => held.may_use_workspace(),
            AreaNeed::WorkspaceAccess => held.holds(Entitlement::WorkspaceAccess),
            AreaNeed::SqlAccess => held.holds(Entitlement::SqlAccess),
            AreaNeed::WorkspaceOrSql => {
                held.holds(Entitlement::WorkspaceAccess) || held.holds(Entitlement::SqlAccess)
            }
            AreaNeed::ComputeCreate => {
                held.holds(Entitlement::WorkspaceAccess)
                    && held.holds(Entitlement::AllowComputeCreate)
            }
        }
    }

    /// The entitlement named in the refusal.
    pub fn named(self) -> &'static str {
        match self {
            AreaNeed::AnyAccess => "WORKSPACE_ACCESS, SQL_ACCESS or CONSUMER_ACCESS",
            AreaNeed::WorkspaceAccess => "WORKSPACE_ACCESS",
            AreaNeed::SqlAccess => "SQL_ACCESS",
            AreaNeed::WorkspaceOrSql => "WORKSPACE_ACCESS or SQL_ACCESS",
            AreaNeed::ComputeCreate => "ALLOW_COMPUTE_CREATE",
        }
    }
}

/// An account user (SCIM User).
#[derive(Clone, Debug, PartialEq)]
pub struct ScimUser {
    pub id: Uuid,
    pub user_name: String,
    pub display_name: Option<String>,
    /// SCIM emails[primary], lower-cased, when userName is not the email
    /// (migration 0036; the token exchange finds a user by either).
    pub email: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
}

impl ScimUser {
    /// The address the identity provider knows this user by: its email,
    /// else its userName when that is an email.
    pub fn sign_in_email(&self) -> Option<String> {
        self.email
            .clone()
            .or_else(|| lake_auth::domain::normalize_email(&self.user_name))
    }
}

/// A service principal; its principal name is its application id.
#[derive(Clone, Debug, PartialEq)]
pub struct ServicePrincipal {
    pub id: Uuid,
    pub application_id: Uuid,
    pub display_name: String,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub created_by: String,
}

impl ServicePrincipal {
    pub fn principal_name(&self) -> String {
        self.application_id.to_string()
    }
}

/// An OAuth client secret: only its hash and last characters are kept.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientSecret {
    pub id: Uuid,
    pub sp_id: Uuid,
    pub hash: String,
    pub hint: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// One role on a group or service principal (a rule set's grant).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleGrant {
    pub target: Uuid,
    pub role: AdminLevel,
    /// The rule-set spelling: users/<name>, groups/<name>, servicePrincipals/<id>.
    pub principal: String,
    /// The tuple subject the grant was written with.
    pub subject: String,
}

/// A workspace assignment's direct entitlements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub workspace_id: Uuid,
    pub principal: String,
    pub principal_type: String,
    pub entitlements: Vec<Entitlement>,
}

/// A personal access token (its value only in the createToken response).
#[derive(Clone, Debug, PartialEq)]
pub struct PersonalToken {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub owner: String,
    pub hash: String,
    pub comment: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
}

/// A compute policy of a workspace (openapi ComputePolicy).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRecord {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub engines: Vec<String>,
    pub sizes: Vec<String>,
    pub max_workers: Option<i64>,
    pub allow_serverless: bool,
    pub max_auto_stop_minutes: Option<i64>,
}

/// A secret scope: names and ACL here, values in the data plane.
#[derive(Clone, Debug, PartialEq)]
pub struct SecretScope {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
}

/// One ACL row of a compute policy, secret scope or the tokens object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectAclRow {
    pub object_type: String,
    pub object_id: Uuid,
    pub principal: String,
    pub level: String,
    pub subject: String,
}

/// SHA-256 hex of a secret value.
pub fn hash_secret(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time comparison of a presented value with a stored hash.
pub fn secret_matches(value: &str, stored: &str) -> bool {
    let ours = hash_secret(value);
    ours.len() == stored.len()
        && ours
            .bytes()
            .zip(stored.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// `lsp_<account>_<random>`: a client secret names its account, so the
/// token endpoint finds the service principal under row-level security
/// without a cross-account lookup.
pub fn client_secret(account: Uuid, random: Uuid, more: Uuid) -> String {
    format!(
        "lsp_{}_{}{}",
        account.simple(),
        random.simple(),
        more.simple()
    )
}

/// The account a client secret names.
pub fn secret_account(secret: &str) -> Option<Uuid> {
    let rest = secret.strip_prefix("lsp_")?;
    let (account, _) = rest.split_once('_')?;
    Uuid::parse_str(account).ok()
}

/// `pat:<account>.<token id>.<random>`: the token value of createToken.
pub fn token_value(account: Uuid, id: Uuid, random: Uuid) -> String {
    format!(
        "pat:{}.{}.{}",
        account.simple(),
        id.simple(),
        random.simple()
    )
}

/// (account, token id) of a token value without its `pat:` prefix.
pub fn token_ids(value: &str) -> Option<(Uuid, Uuid)> {
    let mut parts = value.split('.');
    let account = Uuid::parse_str(parts.next()?).ok()?;
    let id = Uuid::parse_str(parts.next()?).ok()?;
    parts.next()?;
    Some((account, id))
}

/// Roles a rule set may grant on a group or a service principal.
pub fn role_of(raw: &str, on_group: bool) -> Result<AdminLevel, DomainError> {
    let level = AdminLevel::parse(raw)?;
    let scope = if on_group {
        "group"
    } else {
        "service_principal"
    };
    if level.scope() != scope {
        return Err(DomainError::Invalid(format!(
            "{raw} is not a role of a {scope}"
        )));
    }
    Ok(level)
}

#[cfg(test)]
mod tests {
    use super::*;

    // covers("AC-ID-02")
    #[test]
    fn sql_access_alone_opens_sql_but_not_jobs() {
        let sql = Entitlements(vec![Entitlement::SqlAccess]);
        assert!(AreaNeed::of("listQueryHistory", "insights").allowed(&sql));
        assert!(!AreaNeed::of("submitJob", "jobs").allowed(&sql));
        assert!(!AreaNeed::of("listWorkflows", "workflows").allowed(&sql));
        assert!(AreaNeed::of("listComputes", "compute").allowed(&sql));
        assert!(AreaNeed::of("getCompute", "compute").allowed(&sql));
        assert!(!AreaNeed::of("startCompute", "compute").allowed(&sql));
        assert!(AreaNeed::of("listCatalogs", "catalog").allowed(&sql));
        let none = Entitlements(vec![Entitlement::AllowComputeCreate]);
        assert!(!AreaNeed::of("listCatalogs", "catalog").allowed(&none));
        let admin = Entitlements(vec![Entitlement::WorkspaceAdmin]);
        assert!(AreaNeed::of("createCompute", "compute").allowed(&admin));
        let ws = Entitlements(vec![Entitlement::WorkspaceAccess]);
        assert!(!AreaNeed::of("createCompute", "compute").allowed(&ws));
    }

    #[test]
    fn consumer_access_reads_and_queries_ai_objects_but_changes_none() {
        let consumer = Entitlements(vec![Entitlement::ConsumerAccess]);
        for op in [
            "listServingEndpoints",
            "getServingEndpoint",
            "getServingEndpointUsage",
            "queryServingEndpoint",
            "createChatCompletion",
            "createEmbeddings",
            "listVectorSearchEndpoints",
            "listVectorIndexes",
            "getVectorIndex",
            "queryVectorIndex",
            "listFeatureTables",
        ] {
            assert!(AreaNeed::of(op, "ai").allowed(&consumer), "{op}");
        }
        assert!(AreaNeed::of("createDataToken", "serving").allowed(&consumer));
        let ws = Entitlements(vec![Entitlement::WorkspaceAccess]);
        let sql = Entitlements(vec![Entitlement::SqlAccess]);
        for op in [
            "createServingEndpoint",
            "updateServingEndpointConfig",
            "deleteServingEndpoint",
            "createVectorSearchEndpoint",
            "deleteVectorSearchEndpoint",
            "createVectorIndex",
            "deleteVectorIndex",
            "syncVectorIndex",
            "createFeatureTable",
        ] {
            let need = AreaNeed::of(op, "ai");
            assert!(!need.allowed(&consumer), "{op}");
            assert!(!need.allowed(&sql), "{op}");
            assert!(need.allowed(&ws), "{op}");
        }
        // Marts stay WORKSPACE_ACCESS or SQL_ACCESS.
        assert!(!AreaNeed::of("listMarts", "serving").allowed(&consumer));
    }

    #[test]
    fn secrets_and_tokens_name_their_account() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let s = client_secret(a, b, c);
        assert_eq!(secret_account(&s), Some(a));
        assert!(secret_matches(&s, &hash_secret(&s)));
        assert!(!secret_matches("x", &hash_secret(&s)));
        let t = token_value(a, b, c);
        assert_eq!(token_ids(t.strip_prefix("pat:").unwrap()), Some((a, b)));
        assert!(role_of("GROUP_MANAGER", true).is_ok());
        assert!(role_of("GROUP_MANAGER", false).is_err());
        assert!(role_of("SERVICE_PRINCIPAL_USER", false).is_ok());
    }
}
