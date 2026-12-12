//! The unit of work every context shares. A unit of work is one transaction
//! scoped to one tenant: rows and the tuple operations derived from them
//! commit together or not at all (data_paths.grant_change). Each context
//! extends it with its own repositories (lake-catalog's CatalogUnitOfWork,
//! the metastore's UnitOfWork).

use async_trait::async_trait;
use uuid::Uuid;

use crate::application::AppResult;
use crate::domain::TupleOp;

/// One tenant-scoped transaction: the tuple outbox, the identity directory
/// and the commit.
#[async_trait]
pub trait UnitOfWork: Send {
    /// Ordered tuple operations that commit with the rows.
    fn outbox(&mut self) -> &mut dyn TupleOutbox;
    /// Group lookups that turn principal names into tuple subjects.
    fn directory(&mut self) -> &mut dyn GroupDirectory;
    /// Principal names by id.
    fn principals(&mut self) -> &mut dyn PrincipalRepository;
    /// The account's workspaces as other contexts see them.
    fn tenancy(&mut self) -> &mut dyn WorkspaceDirectory;
    /// Commit rows and outbox entries atomically.
    async fn commit(self: Box<Self>) -> AppResult<()>;
}

/// Ordered tuple operations recorded inside the unit of work.
#[async_trait]
pub trait TupleOutbox: Send {
    /// Append operations, in order, to the transaction's outbox.
    async fn enqueue(&mut self, ops: &[TupleOp]) -> AppResult<()>;
}

/// The account's groups as every context reads them: by display name and
/// by (nested) membership (identity.membership_ssot).
#[async_trait]
pub trait GroupDirectory: Send {
    /// The id of the group with this display name, if one exists.
    async fn id_by_name(&mut self, name: &str) -> AppResult<Option<Uuid>>;
    /// Whether `principal` is a direct or nested member of group `group`.
    async fn is_member(&mut self, principal: &str, group: Uuid) -> AppResult<bool>;
}

/// The account's workspaces as contexts other than the workspace one read
/// them (a catalog binding names a workspace).
#[async_trait]
pub trait WorkspaceDirectory: Send {
    /// Whether workspace `id` exists in the account.
    async fn workspace_exists(&mut self, id: Uuid) -> AppResult<bool>;
}

/// Principal names by id: the directory a data token's subject (an id) is
/// read from, so current_user() never comes from a token.
#[async_trait]
pub trait PrincipalRepository: Send {
    /// Remember that `id` names `name` (idempotent).
    async fn record(&mut self, id: Uuid, name: &str) -> AppResult<()>;
    /// The name of principal `id`, if the account has seen it.
    async fn name_of(&mut self, id: Uuid) -> AppResult<Option<String>>;
}

/// The tuple subject stored with a grant, ACL or member row (migration
/// 0007): `user:<id>` or `group:<id>#member`, exactly as its tuple was
/// written. None only for a row written before 0007 that the startup
/// backfill has not reached yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSubject(pub Option<String>);
