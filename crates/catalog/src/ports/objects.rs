//! The phase-9 securables' repository (domain::objects): one store for
//! every type, keyed by type, parent and name.

use async_trait::async_trait;
use lake_kernel::application::AppResult;
use uuid::Uuid;

use crate::domain::{ModelVersion, SecurableKind, UcObject};

/// Where a listing or a name lookup looks: one schema, or the metastore.
/// Listings of schema objects may also span one catalog, or every schema
/// of the metastore (ordered by full name then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Schema(Uuid),
    Metastore(Uuid),
    /// Every schema of one catalog (listings only).
    Catalog(Uuid),
    /// Every schema of the metastore (listings only).
    Schemas(Uuid),
}

impl Scope {
    /// Whether a listing in this scope is keyed by full name.
    pub fn spans_schemas(self) -> bool {
        matches!(self, Scope::Catalog(_) | Scope::Schemas(_))
    }
}

/// Volumes, functions, models, credentials, locations and connections.
#[async_trait]
pub trait ObjectRepository: Send {
    /// Objects of `kind` in `scope` ordered by name (by full name when the
    /// scope spans schemas), strictly after `after`.
    async fn list_objects(
        &mut self,
        kind: SecurableKind,
        scope: Scope,
        after: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<UcObject>>;
    async fn object_by_name(
        &mut self,
        kind: SecurableKind,
        scope: Scope,
        name: &str,
    ) -> AppResult<Option<UcObject>>;
    /// Fails with AlreadyExists on a duplicate name of the type in the scope.
    async fn insert_object(&mut self, object: &UcObject) -> AppResult<()>;
    /// Persist name, comment, owner, spec and updated_*.
    async fn update_object(&mut self, object: &UcObject) -> AppResult<()>;
    async fn delete_object(&mut self, id: Uuid) -> AppResult<()>;
    /// External locations that name storage credential `credential`.
    async fn locations_using(&mut self, credential: Uuid) -> AppResult<Vec<String>>;
    /// Versions of a model, newest first.
    async fn model_versions(&mut self, model: Uuid) -> AppResult<Vec<ModelVersion>>;
    /// Record a version; its number must be the next one (AlreadyExists if not).
    async fn insert_model_version(&mut self, version: &ModelVersion) -> AppResult<()>;
}
