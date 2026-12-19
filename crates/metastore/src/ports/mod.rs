//! Ports of the contexts that are not the catalog: the traits their
//! application needs from the outside world. Adapters implement them (and
//! lake-kernel's and lake-catalog's ports); the application depends only on
//! ports.

pub mod agents;
pub mod ai;
pub mod ai_functions;
pub mod audit;
pub mod compute;
pub mod dashboards;
pub mod evaluations;
pub mod foreign;
pub mod identity;
pub mod insights;
pub mod oltp;
pub mod oltp_daily;
pub mod platform_ops;
pub mod purge;
pub mod qa_spaces;
pub mod quality;
pub mod queue;
pub mod repository;
pub mod search;
pub mod sign_in;
pub mod tenancy;
pub mod tokens;
pub mod workflows;

pub use agents::AgentDirectory;
pub use ai::{AiFleet, AiRepository};
pub use ai_functions::AiFunctionRepository;
pub use audit::{AuditLog, ExportState, SystemTableStore};
pub use compute::{ComputeCredential, ComputeFleet, ComputeRepository, JobCounts, JobPlacement};
pub use dashboards::DashboardRepository;
pub use evaluations::EvaluationRepository;
pub use foreign::{ForeignSyncQueue, ForeignSyncWork};
pub use identity::{
    AccountAdminRepository, ConnectionSecretOptions, IdentityRepository, SecretTombstone,
    SecretTombstones, WorkspaceObjectRepository,
};
pub use insights::QueryHistoryRepository;
pub use oltp::OltpRepository;
pub use oltp_daily::{DueBackup, ExpiredBackup, OltpDailyRepository, OltpFleet};
pub use platform_ops::{FleetRecords, StaffRecords, UsageLedger};
pub use qa_spaces::QaSpaceRepository;
pub use quality::{MonitorItem, QualityMonitorRepository, QualitySchedule};
pub use queue::{Completion, JobLock, JobQueue, LockWait, Placement, ServedSnapshot};
pub use repository::{
    GroupRepository, JobRepository, MartRepository, MetastoreRepository, UnitOfWork,
    UnitOfWorkFactory, WorkspaceRepository,
};
pub use search::SearchRepository;
pub use sign_in::{
    IdentityProviderAdmin, Invitation, NoIdentityProvider, SignInIndex, SignInRepository,
};
pub use tenancy::{
    AccountRow, AccountStore, AuthzStores, DataPlaneStore, HealthReport, PlatformLink,
};
pub use tokens::TokenSigner;
pub use workflows::{TimeZones, WorkflowRepository, WorkflowSchedule};
