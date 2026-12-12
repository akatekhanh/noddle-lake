//! How the metastore logs in to its database (ADR-036 default; P-DATA-01).
//!
//! Service logins: each pool logs in as its own role -
//! LAKE_DATABASE_URL_APP (lake_app, the request path),
//! LAKE_DATABASE_URL_SCHEDULER (lake_scheduler) and
//! LAKE_DATABASE_URL_PLATFORM (lake_platform). None of them is a superuser
//! or BYPASSRLS (checked at start) or can SET ROLE to one. Migrations run
//! in-process only with LAKE_DEV_AUTO_MIGRATE=1, through
//! LAKE_MIGRATE_DATABASE_URL (lake_migrator); otherwise the process refuses
//! a schema that is behind and `lake-metastore migrate` runs them.
//!
//! Fallback, until dev/db-roles.sh has given the roles LOGIN: only
//! LAKE_DATABASE_URL (the superuser) is set, every pool runs SET ROLE on it
//! and migrations run in-process, as before; a warning says so.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Executor, PgPool};

use super::migrate;

/// The three runtime logins.
#[derive(Clone)]
pub struct Logins {
    pub app: String,
    pub scheduler: String,
    pub platform: String,
}

/// Database settings (no URL is ever printed: Debug shows names only).
#[derive(Clone)]
pub struct DatabaseConfig {
    /// Service logins; None = the superuser fallback.
    pub logins: Option<Logins>,
    /// LAKE_DATABASE_URL: the superuser fallback.
    pub superuser: Option<String>,
    /// LAKE_MIGRATE_DATABASE_URL.
    pub migrate: Option<String>,
    /// LAKE_DEV_AUTO_MIGRATE=1: migrate in-process with service logins.
    pub auto_migrate: bool,
}

impl std::fmt::Debug for DatabaseConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseConfig")
            .field("service_logins", &self.logins.is_some())
            .field("superuser_fallback", &self.logins.is_none())
            .field("migrate_url", &self.migrate.is_some())
            .field("auto_migrate", &self.auto_migrate)
            .finish()
    }
}

const LOGIN_VARS: [&str; 3] = [
    "LAKE_DATABASE_URL_APP",
    "LAKE_DATABASE_URL_SCHEDULER",
    "LAKE_DATABASE_URL_PLATFORM",
];

impl DatabaseConfig {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(&|k| std::env::var(k).ok())
    }

    /// Empty values count as unset.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self> {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());
        let [app, scheduler, platform] = LOGIN_VARS.map(get);
        let logins = match (app, scheduler, platform) {
            (Some(app), Some(scheduler), Some(platform)) => Some(Logins {
                app,
                scheduler,
                platform,
            }),
            (None, None, None) => None,
            _ => bail!("set all of {} or none of them", LOGIN_VARS.join(", ")),
        };
        let cfg = DatabaseConfig {
            logins,
            superuser: get("LAKE_DATABASE_URL"),
            migrate: get("LAKE_MIGRATE_DATABASE_URL"),
            auto_migrate: get("LAKE_DEV_AUTO_MIGRATE").is_some_and(|v| v == "1"),
        };
        if cfg.logins.is_none() && cfg.superuser.is_none() {
            bail!(
                "no database login: set {} (service logins) or LAKE_DATABASE_URL",
                LOGIN_VARS.join(", ")
            );
        }
        if cfg.logins.is_some() && cfg.auto_migrate && cfg.migrate.is_none() {
            bail!("LAKE_DEV_AUTO_MIGRATE=1 needs LAKE_MIGRATE_DATABASE_URL (lake_migrator)");
        }
        Ok(cfg)
    }

    /// The URL migrations run through: LAKE_MIGRATE_DATABASE_URL, else the
    /// superuser fallback.
    pub fn migrate_url(&self) -> Option<&str> {
        self.migrate.as_deref().or(self.superuser.as_deref())
    }
}

/// The URL `lake-metastore migrate` runs through: LAKE_MIGRATE_DATABASE_URL,
/// else LAKE_DATABASE_URL.
pub fn migrate_url_from_env() -> Option<String> {
    ["LAKE_MIGRATE_DATABASE_URL", "LAKE_DATABASE_URL"]
        .into_iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// The metastore's pools.
pub struct Pools {
    pub app: PgPool,
    pub scheduler: PgPool,
    pub platform: PgPool,
}

/// Migrate as configured, then open the three pools.
pub async fn open(cfg: &DatabaseConfig) -> Result<Pools> {
    let Some(logins) = &cfg.logins else {
        return open_fallback(cfg).await;
    };
    if cfg.auto_migrate {
        let url = cfg
            .migrate
            .as_deref()
            .context("LAKE_MIGRATE_DATABASE_URL")?;
        migrate::migrate(url).await?;
    }
    let pools = Pools {
        app: login_pool(&logins.app, LOGIN_VARS[0], "app", 16).await?,
        scheduler: login_pool(&logins.scheduler, LOGIN_VARS[1], "scheduler", 4).await?,
        platform: login_pool(&logins.platform, LOGIN_VARS[2], "platform", 4).await?,
    };
    if !cfg.auto_migrate {
        migrate::ensure_current(&pools.app).await?;
    }
    Ok(pools)
}

/// The superuser fallback: migrate in-process, every pool SET ROLEs.
async fn open_fallback(cfg: &DatabaseConfig) -> Result<Pools> {
    let url = cfg.superuser.as_deref().context("LAKE_DATABASE_URL")?;
    tracing::warn!(
        "ADR-036 fallback: the metastore logs in as LAKE_DATABASE_URL and uses SET ROLE; \
         set LAKE_DATABASE_URL_APP, _SCHEDULER and _PLATFORM (dev/db-roles.sh gives the \
         roles LOGIN)"
    );
    migrate::migrate(cfg.migrate_url().unwrap_or(url)).await?;
    let opts = parse(url, "LAKE_DATABASE_URL")?;
    Ok(Pools {
        app: set_role_pool(opts.clone(), "SET ROLE lake_app", 16).await?,
        scheduler: set_role_pool(opts.clone(), "SET ROLE lake_scheduler", 4).await?,
        platform: set_role_pool(opts, "SET ROLE lake_platform", 4).await?,
    })
}

fn parse(url: &str, var: &str) -> Result<PgConnectOptions> {
    url.parse()
        .with_context(|| format!("{var} is not a postgres URL"))
}

/// A pool that logs in as the role of `url`; refused when that role is a
/// superuser or bypasses row-level security (P-DATA-01).
async fn login_pool(url: &str, var: &str, name: &str, size: u32) -> Result<PgPool> {
    let opts = parse(url, var)?.application_name(&format!("lake-metastore:{name}"));
    let pool = PgPoolOptions::new()
        .max_connections(size)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(opts)
        .await
        .with_context(|| format!("connecting with {var}"))?;
    let (role, privileged): (String, bool) = sqlx::query_as(
        "SELECT rolname::text, rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_one(&pool)
    .await?;
    if privileged {
        bail!("{var} logs in as {role}, a superuser or BYPASSRLS role; use its service role");
    }
    tracing::info!(login = %role, pool = name, "database pool");
    Ok(pool)
}

/// The fallback: a pool on the superuser login whose sessions SET ROLE.
pub(crate) async fn set_role_pool(
    opts: PgConnectOptions,
    set_role: &'static str,
    size: u32,
) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(size)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(move |conn, _| {
            Box::pin(async move {
                conn.execute(set_role).await?;
                Ok(())
            })
        })
        .connect_with(opts)
        .await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(vars: &[(&str, &str)]) -> Result<DatabaseConfig> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        DatabaseConfig::from_lookup(&|k| map.get(k).cloned())
    }

    const LOGINS: [(&str, &str); 3] = [
        ("LAKE_DATABASE_URL_APP", "postgres://lake_app@h/m"),
        (
            "LAKE_DATABASE_URL_SCHEDULER",
            "postgres://lake_scheduler@h/m",
        ),
        ("LAKE_DATABASE_URL_PLATFORM", "postgres://lake_platform@h/m"),
    ];

    #[test]
    fn the_superuser_url_alone_is_the_fallback() {
        let c = cfg(&[("LAKE_DATABASE_URL", "postgres://lake@h/m")]).unwrap();
        assert!(c.logins.is_none());
        assert_eq!(c.migrate_url(), Some("postgres://lake@h/m"));
        // Empty service URLs (the e2e harness blanks inherited ones) are unset.
        let blank = [
            ("LAKE_DATABASE_URL", "postgres://lake@h/m"),
            ("LAKE_DATABASE_URL_APP", ""),
        ];
        assert!(cfg(&blank).unwrap().logins.is_none());
    }

    #[test]
    fn service_logins_need_all_three_and_no_superuser() {
        let c = cfg(&LOGINS).unwrap();
        assert!(c.logins.is_some() && c.superuser.is_none() && !c.auto_migrate);
        assert!(cfg(&LOGINS[..2]).is_err());
        assert!(cfg(&[]).is_err());
    }

    #[test]
    fn auto_migrate_needs_its_own_url() {
        let mut vars = LOGINS.to_vec();
        vars.push(("LAKE_DEV_AUTO_MIGRATE", "1"));
        assert!(cfg(&vars).is_err());
        vars.push(("LAKE_MIGRATE_DATABASE_URL", "postgres://lake_migrator@h/m"));
        let c = cfg(&vars).unwrap();
        assert!(c.auto_migrate);
        assert_eq!(c.migrate_url(), Some("postgres://lake_migrator@h/m"));
        assert!(!format!("{c:?}").contains("postgres://"));
    }
}
