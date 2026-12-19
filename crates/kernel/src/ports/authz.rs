//! Authorization ports (P-AUTHZ-01: every decision is a check on a can_*
//! relation made through the Authorizer).

use async_trait::async_trait;
use uuid::Uuid;

use crate::application::AppResult;
use crate::domain::{RelationTuple, TupleOp};

/// Read consistency for a check. Higher consistency skips caches; used for a
/// short window after tuples change, by the checks they reach
/// (data_paths.grant_change, R-09, application::freshness).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consistency {
    MinimizeLatency,
    HigherConsistency,
}

/// `context` holds contextual tuples sent with every check: today exactly one,
/// `user:<caller> caller workspace:<calling workspace>` (authz/model.fga).
/// `account` names the tenant whose authorization store answers: every
/// account has its own store (ADR-024, ADR-005), and no check ever reads
/// another account's tuples.
#[async_trait]
pub trait Authorizer: Send + Sync {
    async fn check(
        &self,
        account: Uuid,
        tuple: &RelationTuple,
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<bool>;
    /// Results in input order. Lists use this, never a list-objects call (R-09).
    async fn batch_check(
        &self,
        account: Uuid,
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
        account: Uuid,
        tuples: &[RelationTuple],
        context: &[RelationTuple],
        consistency: Consistency,
    ) -> AppResult<Vec<bool>> {
        self.batch_check(account, tuples, context, consistency)
            .await
    }
    /// Evaluate `tuples` again past every cache so the store caches their
    /// current answers, which later cached checks then share
    /// (application::freshness); the answers themselves are not used.
    /// Whether it was done: an authorizer without caches to refresh, or one
    /// that failed, returns false and those checks read fresh instead.
    async fn refresh(
        &self,
        _account: Uuid,
        _tuples: &[RelationTuple],
        _context: &[RelationTuple],
    ) -> AppResult<bool> {
        Ok(false)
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

/// The account has no authorization store (a byoc account before its first
/// pull, or a row made outside provisioning): no write to it can succeed
/// until one is provisioned. A TupleWriter returns it inside its error so
/// the relay backs off and, after its attempts, dead-letters the entries.
#[derive(Debug, thiserror::Error)]
#[error("account {0} has no authorization store")]
pub struct NoAuthzStore(pub Uuid);

/// Applies tuple operations to an account's authorization store. Must be idempotent.
#[async_trait]
pub trait TupleWriter: Send + Sync {
    async fn apply(
        &self,
        account: Uuid,
        writes: &[RelationTuple],
        deletes: &[RelationTuple],
    ) -> anyhow::Result<()>;
}

/// Drains committed outbox entries of an account, in order, through a TupleWriter.
#[async_trait]
pub trait OutboxRelay: Send + Sync {
    /// The operations it applied to the store (none when nothing was pending).
    async fn flush(&self, account_id: Uuid) -> AppResult<Vec<TupleOp>>;
}
