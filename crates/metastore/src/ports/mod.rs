//! Ports: the traits the application needs from the outside world. Adapters
//! implement them; the application depends only on these.

pub mod authz;
pub mod queue;
pub mod repository;
pub mod storage;
pub mod system;
pub mod tokens;

pub use authz::{Authorizer, Consistency, OutboxRelay, TupleWriter};
pub use queue::{JobLock, JobQueue, LockWait, ServedSnapshot};
pub use repository::{
    CatalogRepository, GrantRepository, GroupRepository, JobRepository, MartRepository,
    PointerSwap, TableRepository, TupleOutbox, UnitOfWork, UnitOfWorkFactory, WorkspaceRepository,
};
pub use storage::{Access, CredentialRequest, CredentialVendor, MetadataStore, VendedCredential};
pub use system::{Clock, IdGenerator};
pub use tokens::TokenSigner;
