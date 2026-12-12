//! generateDatabaseCredential (business-spec oltp, x-authz check
//! database_instance CAN_USE): a Postgres login for the token's principal,
//! issued in the data plane and valid for at most an hour. The control plane
//! only names the instance; the role, its password and its grants are made
//! here and returned to the caller once (P-BOUNDARY-01).

use super::gate::TokenGate;
use super::query::QueryError;
use super::statements::Clock;
use crate::domain::credentials::{
    InstanceLevel, MAX_TTL_SECS, access_for, connection_limit, password, role_name,
};
use crate::domain::token::DataClaims;
use crate::ports::warehouse::{ControlPlane, IssueError, LoginIssuer, LoginRequest};
use crate::ports::{Authorizer, StoreRef};
use std::sync::Arc;
use uuid::Uuid;

const NO_USE: &str = "PERMISSION_DENIED: you do not have CAN_USE on this database instance.";

/// An issued login; `password` is shown once.
#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseCredential {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
    /// Epoch milliseconds, like the rest of the API (the login's VALID
    /// UNTIL is the same instant in seconds).
    pub expires_at: i64,
}

impl std::fmt::Debug for DatabaseCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseCredential")
            .field("database", &self.database)
            .field("username", &self.username)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl From<IssueError> for QueryError {
    fn from(e: IssueError) -> Self {
        match e {
            IssueError::NotConfigured => {
                Self::FailedPrecondition(format!("FAILED_PRECONDITION: {e}"))
            }
            IssueError::Refused(m) => Self::Invalid(m),
            IssueError::Unavailable(m) => Self::Unavailable(m),
        }
    }
}

pub struct CredentialService {
    gate: TokenGate,
    authorizer: Arc<dyn Authorizer>,
    control: Arc<dyn ControlPlane>,
    issuer: Arc<dyn LoginIssuer>,
    clock: Clock,
}

impl CredentialService {
    pub fn new(
        gate: TokenGate,
        authorizer: Arc<dyn Authorizer>,
        control: Arc<dyn ControlPlane>,
        issuer: Arc<dyn LoginIssuer>,
        clock: Clock,
    ) -> Self {
        Self {
            gate,
            authorizer,
            control,
            issuer,
            clock,
        }
    }

    /// The caller's highest level on the instance, if any.
    async fn level(
        &self,
        store: StoreRef<'_>,
        claims: &DataClaims,
        instance: Uuid,
    ) -> Result<Option<InstanceLevel>, QueryError> {
        let object = format!("database_instance:{instance}");
        let ladder = [
            ("can_own", InstanceLevel::IsOwner),
            ("can_manage", InstanceLevel::CanManage),
            ("can_use", InstanceLevel::CanUse),
        ];
        for (relation, level) in ladder {
            let held = self
                .authorizer
                .holds(store, (claims.sub, claims.ws), relation, &object)
                .await?;
            if held {
                return Ok(Some(level));
            }
        }
        Ok(None)
    }

    /// Issue a login for the instance named `name`.
    pub async fn issue(&self, token: &str, name: &str) -> Result<DatabaseCredential, QueryError> {
        let now = (self.clock)() / 1000;
        let claims = &self.gate.verify(token, now)?;
        let store = self.gate.store(claims)?;
        let session = self.control.database_session(token, name).await?;
        let Some(level) = self.level(store, claims, session.instance_id).await? else {
            return Err(QueryError::PermissionDenied(NO_USE.into()));
        };
        if session.state != "AVAILABLE" {
            return Err(QueryError::FailedPrecondition(format!(
                "FAILED_PRECONDITION: database instance {name} is {}; start it first",
                session.state
            )));
        }
        let (host, port) = self.issuer.endpoint()?;
        let request = LoginRequest {
            role: role_name(&session.database, Uuid::new_v4()),
            password: password(Uuid::new_v4(), Uuid::new_v4()),
            database: session.database.clone(),
            valid_until: now + MAX_TTL_SECS,
            access: access_for(level),
            database_connection_limit: connection_limit(&session.capacity),
        };
        self.issuer.issue(&request).await?;
        Ok(DatabaseCredential {
            host,
            port,
            database: request.database,
            username: request.role,
            password: request.password,
            expires_at: request.valid_until * 1000,
        })
    }
}
