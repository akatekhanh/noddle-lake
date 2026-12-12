//! Read logins on database instances' own databases, for the catalogs the
//! platform registers over them (ADR-032 part 3, AC-FED-01). The control
//! plane names only the database; this data plane issues a read-only login
//! with its own admin login (the same issuance generateDatabaseCredential
//! uses, at CAN_USE's Read access), so no password or connection object
//! ever reaches the control plane (P-BOUNDARY-01).
//!
//! One login per database is kept in memory and reused while it has more
//! than REUSE_MARGIN_SECS left, so listings and statements do not create a
//! Postgres role each; expired ones are dropped by the next issuance, as
//! for every issued login.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use uuid::Uuid;

use super::statements::Clock;
use crate::domain::credentials::{Access, MAX_TTL_SECS, connection_limit, password, role_name};
use crate::ports::warehouse::{IssueError, LoginIssuer, LoginRequest};

/// A cached login is reused only while it has this long left.
const REUSE_MARGIN_SECS: i64 = 900;

/// A read login and where the engine reaches the database.
#[derive(Clone, PartialEq, Eq)]
pub struct ReadLogin {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Never printed.
    pub password: String,
    /// Unix seconds.
    valid_until: i64,
}

impl std::fmt::Debug for ReadLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadLogin")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

impl ReadLogin {
    /// The non-secret options a federated attach takes.
    pub fn options(&self) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("host".to_string(), self.host.clone()),
            ("port".to_string(), self.port.to_string()),
            ("user".to_string(), self.user.clone()),
        ])
    }
}

pub struct InstanceReads {
    issuer: Arc<dyn LoginIssuer>,
    clock: Clock,
    cache: Mutex<BTreeMap<String, ReadLogin>>,
}

impl InstanceReads {
    pub fn new(issuer: Arc<dyn LoginIssuer>, clock: Clock) -> Self {
        Self {
            issuer,
            clock,
            cache: Mutex::new(BTreeMap::new()),
        }
    }

    fn cached(&self, database: &str, now: i64) -> Option<ReadLogin> {
        let cache = self.cache.lock().ok()?;
        cache
            .get(database)
            .filter(|l| l.valid_until - now > REUSE_MARGIN_SECS)
            .cloned()
    }

    /// A read-only login on `database` (`db_<instance id>`).
    pub async fn login(&self, database: &str) -> Result<ReadLogin, IssueError> {
        let now = (self.clock)() / 1000;
        if let Some(login) = self.cached(database, now) {
            return Ok(login);
        }
        let (host, port) = self.issuer.engine_endpoint()?;
        let request = LoginRequest {
            database: database.to_string(),
            role: role_name(database, Uuid::new_v4()),
            password: password(Uuid::new_v4(), Uuid::new_v4()),
            valid_until: now + MAX_TTL_SECS,
            access: Access::Read,
            // The smallest capacity's limit: the engine opens a few
            // connections per scan at most.
            database_connection_limit: connection_limit(""),
        };
        self.issuer.issue(&request).await?;
        let login = ReadLogin {
            host,
            port,
            user: request.role,
            password: request.password,
            valid_until: request.valid_until,
        };
        if let Ok(mut cache) = self.cache.lock() {
            cache.retain(|_, l| l.valid_until - now > REUSE_MARGIN_SECS);
            cache.insert(database.to_string(), login.clone());
        }
        Ok(login)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    struct Counting {
        issued: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl LoginIssuer for Counting {
        fn endpoint(&self) -> Result<(String, u16), IssueError> {
            Ok(("apps.example".into(), 6432))
        }
        fn engine_endpoint(&self) -> Result<(String, u16), IssueError> {
            Ok(("127.0.0.1".into(), 5443))
        }
        async fn issue(&self, request: &LoginRequest) -> Result<(), IssueError> {
            assert_eq!(request.access, Access::Read);
            self.issued.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_read_login_is_reused_until_it_nears_expiry() {
        let issuer = Arc::new(Counting {
            issued: AtomicUsize::new(0),
        });
        let now = Arc::new(AtomicI64::new(1_000_000_000));
        let clock_now = now.clone();
        let clock: Clock = Arc::new(move || clock_now.load(Ordering::SeqCst));
        let reads = InstanceReads::new(issuer.clone(), clock);
        let db = "db_0123456789abcdef0123456789abcdef";
        let first = reads.login(db).await.unwrap();
        assert_eq!(first.host, "127.0.0.1");
        assert_eq!(first.options()["port"], "5443");
        assert!(first.user.starts_with("nl_0123456789ab_"));
        assert!(!format!("{first:?}").contains(&first.password));
        assert_eq!(reads.login(db).await.unwrap(), first);
        assert_eq!(issuer.issued.load(Ordering::SeqCst), 1);
        // Past the reuse margin (clock in ms): a new login.
        now.fetch_add(
            (MAX_TTL_SECS - REUSE_MARGIN_SECS + 1) * 1000,
            Ordering::SeqCst,
        );
        assert_ne!(reads.login(db).await.unwrap(), first);
        assert_eq!(issuer.issued.load(Ordering::SeqCst), 2);
    }
}
