//! Ports: the traits the application needs from the outside world. Adapters
//! implement them; the application depends only on these.

pub mod authz;
pub mod repository;
pub mod storage;
pub mod system;

pub use authz::{Authorizer, Consistency, OutboxRelay, TupleWriter};
pub use repository::{
    CatalogRepository, GrantRepository, JobRepository, TableRepository, TupleOutbox, UnitOfWork,
    UnitOfWorkFactory,
};
pub use storage::{Access, CredentialRequest, CredentialVendor, MetadataStore, VendedCredential};
pub use system::{Clock, IdGenerator};
