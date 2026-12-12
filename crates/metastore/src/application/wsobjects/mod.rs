//! The permissions API over workspace objects (business-spec
//! permissions_api; AC-PERM-10), compute policies and secret scopes.
//!
//! Jobs, workflows, computes and database instances keep their own ACL:
//! the API reads and changes it through their services (each checks its
//! CAN_MANAGE). Compute policies, secret scopes and the workspace's tokens
//! object keep theirs in `workspace_object_acl`, checked here as the caller.
//! Serving and vector search endpoints keep theirs in their own ACL tables
//! (ai_acl), also checked here as the caller.
//! Workspace admins hold the managing level on every object, shown as an
//! inherited entry from `workspace-admins`.

mod acl;
mod ai_acl;
mod policies;
mod scopes;

pub use acl::{AclEntry, AclLevel, ObjectPermissions};
pub(crate) use policies::{may_create_compute, policy_for};

use std::sync::Arc;

use super::Core;
use super::compute::ComputeService;
use super::jobs::JobService;
use super::oltp::OltpService;
use super::workflows::WorkflowService;

/// Compute policies, secret scopes and the permissions API.
#[derive(Clone)]
pub struct WorkspaceObjectService {
    core: Arc<Core>,
    jobs: JobService,
    workflows: WorkflowService,
    compute: ComputeService,
    oltp: OltpService,
}

/// The services whose ACL the permissions API delegates to.
pub struct Delegates {
    pub jobs: JobService,
    pub workflows: WorkflowService,
    pub compute: ComputeService,
    pub oltp: OltpService,
}

impl WorkspaceObjectService {
    pub(super) fn new(core: Arc<Core>, d: Delegates) -> Self {
        WorkspaceObjectService {
            core,
            jobs: d.jobs,
            workflows: d.workflows,
            compute: d.compute,
            oltp: d.oltp,
        }
    }
}
