//! Ports the catalog needs from the outside world. The metastore's
//! adapters implement them; the application depends only on these and on
//! lake-kernel's ports.

pub mod foreign;
pub mod metric_views;
pub mod objects;
pub mod repository;
pub mod storage;

pub use foreign::{ForeignRepository, SyncRequest};
pub use metric_views::{MetricViewRepository, StoredDefinition};
pub use objects::{ObjectRepository, Scope};
pub use repository::{
    CatalogRepository, CatalogUnitOfWork, CatalogUnitOfWorkFactory, GrantRepository, NewGrant,
    PointerSwap, PolicyRepository, TableRepository,
};
pub use storage::{
    Access, CredentialRequest, CredentialVendor, MetadataStore, SignedGrant, StorageKeys,
    VendedCredential,
};
