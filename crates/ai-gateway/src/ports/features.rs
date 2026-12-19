//! What feature serving needs (phase 17, P17c): the control plane's
//! feature-session, the online tables in the operational Postgres of this
//! data plane, and an engine for on-demand functions.

use std::sync::Arc;

use crate::domain::AiError;
use crate::domain::features::{FeatureSession, FunctionSpec, Record};

/// The AI channel's feature-session, acting for the caller's data token.
#[async_trait::async_trait]
pub trait FeatureControl: Send + Sync {
    /// The feature spec served entity `entity` of endpoint `endpoint`
    /// serves, after CAN_QUERY (caller) and EXECUTE / SELECT (creator).
    async fn feature_session(
        &self,
        data_token: &str,
        endpoint: &str,
        entity: &str,
    ) -> Result<FeatureSession, AiError>;
}

/// One read of an online table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnlineRead<'a> {
    pub database: &'a str,
    /// Postgres `schema.table`.
    pub table: &'a str,
    pub key_columns: &'a [String],
    pub columns: &'a [String],
    /// Distinct keys, each key's parts as text in key column order.
    pub keys: &'a [Vec<String>],
}

/// The online tables, read with the database's read-only role.
#[async_trait::async_trait]
pub trait OnlineStore: Send + Sync {
    /// The rows found, by key (text forms): a key not there is absent.
    async fn lookup(&self, read: OnlineRead<'_>) -> Result<Vec<(Vec<String>, Record)>, AiError>;
}

/// Evaluates on-demand functions with no catalog and no file access.
#[async_trait::async_trait]
pub trait OnDemand: Send + Sync {
    /// `f` once per record of `args` (arguments as text, None for null),
    /// in order; each result is JSON (null for SQL NULL).
    async fn evaluate(
        &self,
        f: &FunctionSpec,
        args: Vec<Vec<Option<String>>>,
    ) -> Result<Vec<serde_json::Value>, AiError>;
}

/// Everything feature serving is built from.
#[derive(Clone)]
pub struct FeatureBackends {
    pub control: Arc<dyn FeatureControl>,
    pub store: Arc<dyn OnlineStore>,
    pub on_demand: Arc<dyn OnDemand>,
}
