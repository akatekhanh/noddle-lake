//! Pure domain of the contexts that are not the catalog (tenancy, accounts
//! and workspaces, groups, jobs, serving, OLTP, audit, system-table export):
//! value objects, entities and rules from contracts/business-spec.yaml.
//! Shared types live in lake-kernel, the catalog's in lake-catalog.
//! No I/O, no async, no framework crates (guarded by tests/test_spec.py P-LAYER-01).

pub mod account_admin;
pub mod acl_level;
pub mod ai;
pub mod ai_functions;
pub mod audit;
pub mod compute;
pub mod dashboards;
pub mod data_plane;
pub mod gateway;
pub mod group;
pub mod identity;
pub mod insights;
pub mod job;
pub mod job_ai;
pub mod job_view;
pub mod mart;
pub mod metastore_info;
pub mod oltp;
pub mod oltp_daily;
pub mod platform_ops;
pub mod qa_spaces;
pub mod quality;
pub mod search;
pub mod stream;
pub mod system_export;
pub mod system_tables;
pub mod tenancy;
pub mod token;
pub mod workflow;
pub mod workspace;
pub mod wsobjects;

pub use acl_level::{AclLevel, acl_change};
pub use audit::{AuditEvent, AuditKey, AuditQuery, Outcome};
pub use data_plane::{
    Admission, ConnectedAgent, DataPlane, DeploymentMode, PlaneAgent, PlaneKind, Refusal,
};
pub use group::{Group, GroupChange, MembershipDiff};
pub use job::{Job, JobKind, JobStatus, NewJob};
pub use job_view::{Held, JobKey, JobQuery, JobView};
pub use mart::Mart;
pub use metastore_info::{MetastoreChange, MetastoreRecord};
pub use oltp::{
    ChangeFeed, CleanupTarget, DatabaseInstance, InstanceLevel, InstanceState, OltpCleanup,
    SyncMode, SyncedTable,
};
pub use system_export::{ExportRange, JobRun, SourceRows};
pub use system_tables::{SystemSource, SystemTable};
pub use tenancy::{Account, AccountStatus, DeploymentState, Engine, Product, Quotas};
pub use token::{AccessTokenClaims, DataTokenClaims, JobTokenClaims};
pub use workspace::{DeploymentName, Workspace};
