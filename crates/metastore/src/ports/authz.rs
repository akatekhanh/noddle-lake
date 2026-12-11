//! Authorization ports (P-AUTHZ-01: every decision is a check on a can_*
//! relation made through the Authorizer).

use async_trait::async_trait;
use uuid::Uuid;

use crate::application::AppResult;
use crate::domain::RelationTuple;

/// Read consistency for a check. Higher consistency skips caches; used for a
/// short window after tuples change (data_paths.grant_change, R-09).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consistency {
    MinimizeLatency,
    HigherConsistency,
}

/// `context` holds contextual tuples sent with every check: today exactly one,
/// `user:<caller> caller workspace:<calling workspace>` (authz/model.fga).
#[async_trait]
pub trait Authorizer: Send + Sync {
    async fn check(
        &self,
        tuple: &RelationTuple,
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<bool>;
    /// Results in input order. Lists use this, never a list-objects call (R-09).
    async fn batch_check(
        &self,
        tuples: &[RelationTuple],
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<Vec<bool>>;
    /// Like batch_check, but asked to describe what a subject holds
    /// (getCurrentPrincipal, getEffectivePermissions), never to decide
    /// whether a request proceeds. Kept apart from checks so the P-AUTHZ-02
    /// recording tests see only the declared checks.
    async fn explain(
        &self,
        tuples: &[RelationTuple],
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<Vec<bool>> {
        self.batch_check(tuples, context, consistency).await
    }
    /// Whether the model defines `relation` on `object_type` (grants of a
    /// privilege the model does not carry yet are refused).
    fn has_relation(&self, object_type: &str, relation: &str) -> bool;
}

/// The authorization store refused a write as invalid (OpenFGA
/// `validation_error`): retrying cannot succeed. A TupleWriter returns it
/// inside its error so the relay can dead-letter the batch; any other error
/// (transport, outage) is retried.
#[derive(Debug, thiserror::Error)]
#[error("the authorization store refused the tuples: {0}")]
pub struct TuplesRejected(pub String);

/// Applies tuple operations to the authorization store. Must be idempotent.
#[async_trait]
pub trait TupleWriter: Send + Sync {
    async fn apply(
        &self,
        writes: &[RelationTuple],
        deletes: &[RelationTuple],
    ) -> anyhow::Result<()>;
}

/// Drains committed outbox entries of an account, in order, through a TupleWriter.
#[async_trait]
pub trait OutboxRelay: Send + Sync {
    async fn flush(&self, account_id: Uuid) -> AppResult<()>;
}
