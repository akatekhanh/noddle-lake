//! putSecret and deleteSecret (business-spec workspace_objects
//! secret_scope, x-authz check secret_scope WRITE) and putConnectionSecrets
//! (x-authz check connection MANAGE): the value is stored in this data
//! plane's secret store, encrypted at rest, and never leaves it
//! (P-BOUNDARY-01). The control plane only learns key names and times
//! (gateway channels `secret-key` and `connection-secret-options`).
//!
//! data token -> OpenFGA `can_write` on `secret_scope:<id>` (as the token's
//! principal, acting from its workspace, so another workspace's scope is
//! refused) -> store or delete the value -> record the key name with the
//! control plane, which checks WRITE again. A failed record leaves the
//! value stored; repeating the call is harmless.

use super::gate::TokenGate;
use super::query::QueryError;
use super::statements::Clock;
use crate::domain::secrets::{
    KeyOwner, Namespace, SecretRuleError, Stamp, check_key, check_options, check_value,
};
use crate::ports::Authorizer;
use crate::ports::secrets::{SecretKeyRegistry, SecretStore, SecretStoreError};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

const NO_WRITE: &str = "PERMISSION_DENIED: you do not have WRITE on this secret scope.";

impl From<SecretRuleError> for QueryError {
    fn from(e: SecretRuleError) -> Self {
        Self::Invalid(e.to_string())
    }
}

impl From<SecretStoreError> for QueryError {
    fn from(e: SecretStoreError) -> Self {
        match e {
            SecretStoreError::NotConfigured => Self::FailedPrecondition(e.to_string()),
            SecretStoreError::Corrupt | SecretStoreError::Unavailable(_) => {
                Self::Unavailable(e.to_string())
            }
        }
    }
}

pub struct SecretService {
    gate: TokenGate,
    authorizer: Arc<dyn Authorizer>,
    registry: Arc<dyn SecretKeyRegistry>,
    store: Arc<dyn SecretStore>,
    clock: Clock,
}

fn scope_id(raw: &str) -> Result<Uuid, QueryError> {
    Uuid::parse_str(raw)
        .map_err(|_| QueryError::NotFound(format!("NOT_FOUND: secret scope {raw} does not exist")))
}

impl SecretService {
    pub fn new(
        gate: TokenGate,
        authorizer: Arc<dyn Authorizer>,
        registry: Arc<dyn SecretKeyRegistry>,
        store: Arc<dyn SecretStore>,
        clock: Clock,
    ) -> Self {
        Self {
            gate,
            authorizer,
            registry,
            store,
            clock,
        }
    }

    /// The scope and whose data key seals its values (the token's
    /// account), after the token and WRITE checks.
    async fn writable(&self, token: &str, scope: &str) -> Result<(Uuid, KeyOwner), QueryError> {
        let now = (self.clock)() / 1000;
        let claims = self.gate.verify(token, now)?;
        let store = self.gate.store(&claims)?;
        let scope = scope_id(scope)?;
        let object = format!("secret_scope:{scope}");
        let allowed = self
            .authorizer
            .holds(store, (claims.sub, claims.ws), "can_write", &object)
            .await?;
        if !allowed {
            return Err(QueryError::PermissionDenied(NO_WRITE.into()));
        }
        Ok((scope, KeyOwner::of(claims.acc)))
    }

    /// putSecret: store or replace `key` in the scope.
    pub async fn put(
        &self,
        token: &str,
        scope: &str,
        key: &str,
        value: &str,
    ) -> Result<(), QueryError> {
        check_key(key)?;
        check_value(value)?;
        let (scope, owner) = self.writable(token, scope).await?;
        let now = (self.clock)();
        let stamp = Stamp {
            owner,
            updated_at: now,
        };
        self.store
            .put(&Namespace::Scope(scope), key, value, stamp)
            .await?;
        self.registry
            .record_secret_key(token, scope, key, Some(now))
            .await?;
        Ok(())
    }

    /// deleteSecret: remove `key` from the scope; NOT_FOUND when it is not
    /// stored here.
    pub async fn delete(&self, token: &str, scope: &str, key: &str) -> Result<(), QueryError> {
        check_key(key)?;
        let (scope, _) = self.writable(token, scope).await?;
        let existed = self.store.delete(&Namespace::Scope(scope), key).await?;
        self.registry
            .record_secret_key(token, scope, key, None)
            .await?;
        if !existed {
            return Err(QueryError::NotFound(format!(
                "NOT_FOUND: secret {key} does not exist in this scope"
            )));
        }
        Ok(())
    }

    /// putConnectionSecrets: replace the connection's secret options. The
    /// control plane resolves `name`, checks MANAGE and records the option
    /// names; the values go to namespace `connection-<id>`, and options
    /// left out of `options` are removed.
    pub async fn put_connection(
        &self,
        token: &str,
        name: &str,
        options: &BTreeMap<String, String>,
    ) -> Result<(), QueryError> {
        check_options(options.iter())?;
        let now = (self.clock)();
        let claims = self.gate.verify(token, now / 1000)?;
        let stamp = Stamp {
            owner: KeyOwner::of(claims.acc),
            updated_at: now,
        };
        let keys: Vec<String> = options.keys().cloned().collect();
        let id = self
            .registry
            .record_connection_secrets(token, name, &keys, now)
            .await?;
        let namespace = Namespace::Connection(id);
        for (old, _) in self.store.list(&namespace).await? {
            if !options.contains_key(&old) {
                self.store.delete(&namespace, &old).await?;
            }
        }
        for (key, value) in options {
            self.store.put(&namespace, key, value, stamp).await?;
        }
        Ok(())
    }
}
