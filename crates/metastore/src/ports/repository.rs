//! The metastore's unit of work: the catalog's plus the repositories of the
//! other contexts (jobs, workspaces and groups, serving, OLTP). One
//! transaction scoped to one tenant; rows and the tuple operations derived
//! from them commit together or not at all (data_paths.grant_change).

use async_trait::async_trait;
use lake_catalog::ports::CatalogUnitOfWork;
use lake_kernel::application::AppResult;
use lake_kernel::domain::Tenant;
use lake_kernel::ports::{GroupDirectory, StoredSubject};
use uuid::Uuid;

use crate::domain::{AclLevel, Group, Job, JobQuery, Mart, MembershipDiff, Workspace};
use lake_kernel::domain::AdminLevel;

#[async_trait]
pub trait UnitOfWorkFactory: Send + Sync {
    /// Begin a transaction bound to `tenant` for its whole life.
    async fn begin(&self, tenant: Tenant) -> AppResult<Box<dyn UnitOfWork>>;
}

/// The catalog's unit of work plus every other context's repositories.
pub trait UnitOfWork: CatalogUnitOfWork {
    fn jobs(&mut self) -> &mut dyn JobRepository;
    fn workspaces(&mut self) -> &mut dyn WorkspaceRepository;
    fn groups(&mut self) -> &mut dyn GroupRepository;
    fn marts(&mut self) -> &mut dyn MartRepository;
    fn oltp(&mut self) -> &mut dyn super::OltpRepository;
    /// Computes of the calling workspace.
    fn computes(&mut self) -> &mut dyn super::ComputeRepository;
    /// The account's metastores as the account console manages them.
    fn metastores(&mut self) -> &mut dyn MetastoreRepository;
    /// Workflows of the calling workspace, their schedules and runs.
    fn workflows(&mut self) -> &mut dyn super::WorkflowRepository;
    /// Query history (M1) of the calling workspace.
    fn query_history(&mut self) -> &mut dyn super::QueryHistoryRepository;
    /// Database instances' state, settings and backups.
    fn oltp_daily(&mut self) -> &mut dyn super::OltpDailyRepository;
    /// Serving endpoints, vector search and feature tables (phase 10).
    fn ai(&mut self) -> &mut dyn super::AiRepository;
    /// The workspace's AI function defaults (phase 14, migration 0038).
    fn ai_functions(&mut self) -> &mut dyn super::AiFunctionRepository;
    /// Dashboards of the calling workspace and their ACL (phase 15, migration 0040).
    fn dashboards(&mut self) -> &mut dyn super::DashboardRepository;
    /// Q&A spaces of the calling workspace and their ACL (phase 16, migration 0043).
    fn qa_spaces(&mut self) -> &mut dyn super::QaSpaceRepository;
    /// Evaluation datasets and runs (phase 17, migration 0046).
    fn evaluations(&mut self) -> &mut dyn super::EvaluationRepository;
    /// Quality monitors and their refreshes (phase 17, migration 0044).
    fn quality_monitors(&mut self) -> &mut dyn super::QualityMonitorRepository;
    /// Users, service principals, secrets, roles and assignments (phase 9).
    fn identity(&mut self) -> &mut dyn super::IdentityRepository;
    /// Tokens, compute policies, secret scopes and their ACLs (phase 9).
    fn workspace_objects(&mut self) -> &mut dyn super::WorkspaceObjectRepository;
    /// Holders of the account_admin role (AC-ID-03).
    fn account_admins(&mut self) -> &mut dyn super::AccountAdminRepository;
    /// Users by email and subject bindings (ADR-016, migration 0036).
    fn sign_in(&mut self) -> &mut dyn super::SignInRepository;
    /// Catalog search candidates (phase 14, migration 0039).
    fn search(&mut self) -> &mut dyn super::SearchRepository;
}

/// The account's metastores (openapi MetastoreInfo).
#[async_trait]
pub trait MetastoreRepository: Send {
    /// Every metastore of the account, by name.
    async fn list(&mut self) -> AppResult<Vec<crate::domain::MetastoreRecord>>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<crate::domain::MetastoreRecord>>;
    /// Save owner, owner subject, region, storage root and external access.
    async fn save(&mut self, record: &crate::domain::MetastoreRecord) -> AppResult<()>;
    /// Catalogs of the metastore.
    async fn catalog_count(&mut self, id: Uuid) -> AppResult<i64>;
}

#[async_trait]
pub trait JobRepository: Send {
    async fn insert(&mut self, job: &Job) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Job>>;
    /// Jobs of `workspace` in listing order (created_at, id descending),
    /// strictly after `q.after`, at most `q.limit`.
    async fn list(&mut self, workspace: Uuid, q: &JobQuery) -> AppResult<Vec<Job>>;
    async fn update(&mut self, job: &Job) -> AppResult<()>;
    async fn acl(&mut self, job: Uuid) -> AppResult<Vec<(String, AclLevel)>>;
    /// Returns true when the row is new; `subject` is its tuple's subject.
    async fn acl_add(
        &mut self,
        job: Uuid,
        principal: &str,
        level: AclLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn acl_remove(
        &mut self,
        job: Uuid,
        principal: &str,
        level: AclLevel,
    ) -> AppResult<Option<StoredSubject>>;
}

/// Workspaces of the account and their members (admin_scopes.workspace).
#[async_trait]
pub trait WorkspaceRepository: Send {
    /// Record the account row (idempotent).
    async fn ensure_account(&mut self, name: &str) -> AppResult<()>;
    /// Fails with AlreadyExists on a duplicate name.
    async fn insert(&mut self, workspace: &Workspace) -> AppResult<()>;
    /// Workspaces of the account now, and those created after `since`
    /// (tenancy.quotas; workspaces are never deleted).
    async fn usage(&mut self, since: chrono::DateTime<chrono::Utc>) -> AppResult<(i64, i64)>;
    async fn by_id(&mut self, id: Uuid) -> AppResult<Option<Workspace>>;
    async fn by_name(&mut self, name: &str) -> AppResult<Option<Workspace>>;
    /// Workspaces ordered by name, strictly after `after`.
    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Workspace>>;
    /// (principal, role) rows, ordered by principal.
    async fn members(&mut self, workspace: Uuid) -> AppResult<Vec<(String, AdminLevel)>>;
    /// Returns true when the row is new; `subject` is its tuple's subject.
    async fn add_member(
        &mut self,
        workspace: Uuid,
        principal: &str,
        role: AdminLevel,
        subject: &str,
    ) -> AppResult<bool>;
    /// The removed row's subject, or None when there was no such row.
    async fn remove_member(
        &mut self,
        workspace: Uuid,
        principal: &str,
        role: AdminLevel,
    ) -> AppResult<Option<StoredSubject>>;
}

/// Account-level groups, the membership source of truth (identity.membership_ssot).
#[async_trait]
pub trait GroupRepository: GroupDirectory {
    /// Groups ordered by display name; `name` narrows to an exact display name.
    async fn list(&mut self, name: Option<&str>) -> AppResult<Vec<Group>>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Group>>;
    /// Fails with AlreadyExists on a duplicate display name.
    async fn insert(&mut self, group: &Group) -> AppResult<()>;
    /// Persist the display name and apply a membership difference.
    async fn save(&mut self, group: &Group, diff: &MembershipDiff) -> AppResult<()>;
    async fn delete(&mut self, id: Uuid) -> AppResult<()>;
    /// Whether `name` holds a grant, an ACL level, a workspace role or an
    /// ownership as a user: in the account, and among the calling
    /// workspace's jobs and database instances.
    async fn held_by_user(&mut self, name: &str) -> AppResult<bool>;
}

/// Serving marts of the calling workspace.
#[async_trait]
pub trait MartRepository: Send {
    /// Fails with AlreadyExists on a duplicate name in the workspace.
    async fn insert(&mut self, mart: &Mart) -> AppResult<()>;
    async fn get(&mut self, id: Uuid) -> AppResult<Option<Mart>>;
    /// Marts ordered by name, strictly after `after`.
    async fn list(&mut self, after: Option<&str>, limit: usize) -> AppResult<Vec<Mart>>;
    async fn update(&mut self, mart: &Mart) -> AppResult<()>;
}
