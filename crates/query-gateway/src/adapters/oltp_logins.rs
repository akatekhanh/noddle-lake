//! LoginIssuer on operational Postgres through lake-oltp's DatabaseAdmin
//! (wire protocol only). The admin login stays in the data plane.

use crate::domain::credentials::{Access, role_prefix};
use crate::ports::warehouse::{IssueError, LoginIssuer, LoginRequest};
use lake_oltp::ports::{DatabaseAdmin, Login, OltpError};
use std::sync::Arc;

pub struct OltpLogins {
    /// None when the gateway has no operational Postgres configured.
    admin: Option<Arc<dyn DatabaseAdmin>>,
    /// Where apps connect, when not where the admin login connects.
    host: Option<String>,
    port: Option<u16>,
}

impl OltpLogins {
    pub fn new(
        admin: Option<Arc<dyn DatabaseAdmin>>,
        host: Option<String>,
        port: Option<u16>,
    ) -> Self {
        Self { admin, host, port }
    }

    fn admin(&self) -> Result<&Arc<dyn DatabaseAdmin>, IssueError> {
        self.admin.as_ref().ok_or(IssueError::NotConfigured)
    }
}

#[async_trait::async_trait]
impl LoginIssuer for OltpLogins {
    fn endpoint(&self) -> Result<(String, u16), IssueError> {
        let (host, port) = self.admin()?.endpoint();
        Ok((self.host.clone().unwrap_or(host), self.port.unwrap_or(port)))
    }

    /// Where the admin login connects: this process reaches the server
    /// there, whatever host apps are told.
    fn engine_endpoint(&self) -> Result<(String, u16), IssueError> {
        Ok(self.admin()?.endpoint())
    }

    async fn issue(&self, request: &LoginRequest) -> Result<(), IssueError> {
        let login = Login {
            database: request.database.clone(),
            role: request.role.clone(),
            password: request.password.clone(),
            valid_until: request.valid_until,
            write: request.access == Access::ReadWrite,
            database_connection_limit: request.database_connection_limit,
            role_prefix: role_prefix(&request.database),
        };
        self.admin()?
            .issue_login(&login)
            .await
            .map_err(|e| match e {
                OltpError::Refused(m) => IssueError::Refused(m),
                OltpError::Unavailable(m) => IssueError::Unavailable(m),
            })
    }
}
