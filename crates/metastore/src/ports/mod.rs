//! Ports: the traits the application needs from the outside world. Adapters
//! implement them; the application depends only on these.

pub mod agents;
pub mod authz;
pub mod oltp;
pub mod queue;
pub mod repository;
pub mod storage;
pub mod system;
pub mod tokens;

pub use agents::AgentDirectory;
pub use authz::{Authorizer, Consistency, OutboxRelay, TupleWriter, TuplesRejected};
pub use oltp::OltpRepository;
pub use queue::{Completion, JobLock, JobQueue, LockWait, ServedSnapshot};
pub use repository::{
    CatalogRepository, GrantRepository, GroupRepository, JobRepository, MartRepository, NewGrant,
    PointerSwap, PolicyRepository, PrincipalRepository, StoredSubject, TableRepository,
    TupleOutbox, UnitOfWork, UnitOfWorkFactory, WorkspaceRepository,
};
pub use storage::{
    Access, CredentialRequest, CredentialVendor, MetadataStore, SignedGrant, StorageKeys,
    VendedCredential,
};
pub use system::{Clock, IdGenerator};
pub use tokens::TokenSigner;
