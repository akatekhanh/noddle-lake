//! Schema migrations (ADR-015, versioned, append-only) and the schema check
//! of a process that does not migrate (ADR-036 default).
//!
//! Migration 0029 hands every object to lake_owner. Migrating then always
//! runs as lake_owner (SET ROLE), whoever logs in:
//! - lake_migrator (LAKE_MIGRATE_DATABASE_URL) is a member of lake_owner
//!   with SET only;
//! - a superuser (the fallback, LAKE_DATABASE_URL) runs the migrations up to
//!   0029 as itself, since 0029 creates the roles, and every later one as
//!   lake_owner, so ownership is the same in both modes.

use std::borrow::Cow;

use anyhow::{Context, Result, bail};
use sqlx::migrate::Migrator;
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, Executor, PgConnection, PgPool};

pub(crate) static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Version of migration `login_roles`: roles, lake_owner ownership.
pub(crate) const ROLES_VERSION: i64 = 29;

/// Version of migration `account_purge`: lake_purger_cover() (ADR-039).
#[cfg(test)]
const PURGE_VERSION: i64 = 33;

/// The owner of every metastore object.
const OWNER: &str = "lake_owner";

/// Apply pending migrations through `url` (a lake_migrator or a superuser
/// login). Never creates the database.
pub async fn migrate(url: &str) -> Result<()> {
    let opts: PgConnectOptions = url.parse().context("migration database URL")?;
    let mut conn = PgConnection::connect_with(&opts)
        .await
        .context("connecting to the metastore database to migrate")?;
    let result = run(&mut conn).await;
    conn.close().await?;
    result
}

async fn run(conn: &mut PgConnection) -> Result<()> {
    let (superuser, owner_exists): (bool, bool) = sqlx::query_as(
        "SELECT current_setting('is_superuser') = 'on', \
                EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $1)",
    )
    .bind(OWNER)
    .fetch_one(&mut *conn)
    .await?;
    if !superuser && !owner_exists {
        bail!("role {OWNER} is missing: run dev/db-roles.sh (as the cluster superuser)");
    }
    if superuser && !roles_applied(conn).await? {
        head().run(&mut *conn).await.context("running migrations")?;
    }
    conn.execute("SET ROLE lake_owner")
        .await
        .context("SET ROLE lake_owner (the migration login must be a member: dev/db-roles.sh)")?;
    MIGRATOR
        .run(&mut *conn)
        .await
        .context("running migrations")?;
    Ok(())
}

/// The migrations up to and including ROLES_VERSION (the superuser's part).
fn head() -> Migrator {
    Migrator {
        migrations: Cow::Owned(
            MIGRATOR
                .iter()
                .filter(|m| m.version <= ROLES_VERSION)
                .cloned()
                .collect(),
        ),
        // Only run before 0029 is applied, so nothing later is applied yet;
        // set anyway, a race with a newer process must not fail the start.
        ignore_missing: true,
        locking: MIGRATOR.locking,
        no_tx: MIGRATOR.no_tx,
    }
}

async fn roles_applied(conn: &mut PgConnection) -> Result<bool> {
    let table: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(&mut *conn)
        .await?;
    if !table {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version = $1 AND success)",
    )
    .bind(ROLES_VERSION)
    .fetch_one(&mut *conn)
    .await?)
}

/// Refuse to serve on a schema that is behind this build (a process that
/// does not migrate itself; lake_app may read _sqlx_migrations, 0029).
pub(crate) async fn ensure_current(pool: &PgPool) -> Result<()> {
    let applied: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(pool)
            .await
            .context("reading the schema version (_sqlx_migrations)")?;
    let missing: Vec<i64> = MIGRATOR
        .iter()
        .map(|m| m.version)
        .filter(|v| !applied.contains(v))
        .collect();
    if !missing.is_empty() {
        bail!(
            "the metastore schema is behind this build (missing migrations {missing:?}): run \
             `lake-metastore migrate` with LAKE_MIGRATE_DATABASE_URL, or set \
             LAKE_DEV_AUTO_MIGRATE=1 in dev"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_roles_migration_is_the_one_the_head_ends_at() {
        let roles: Vec<_> = MIGRATOR
            .iter()
            .filter(|m| m.description.contains("login roles"))
            .collect();
        assert_eq!(roles.len(), 1);
        assert_eq!(roles[0].version, ROLES_VERSION);
        assert_eq!(head().iter().last().unwrap().version, ROLES_VERSION);
        assert!(head().iter().all(|m| m.version <= ROLES_VERSION));
    }

    /// `ALTER ROLE <role> SET <name> = '<value>'` lines of `sql` for lake_* roles.
    fn role_settings(sql: &str) -> BTreeSet<String> {
        sql.lines()
            .map(str::trim)
            .filter(|l| l.starts_with("ALTER ROLE lake_") && l.contains(" SET "))
            .map(|l| l.trim_end_matches(';').to_string())
            .collect()
    }

    #[test]
    fn role_settings_match_the_dev_cluster_init() {
        let migration = MIGRATOR
            .iter()
            .find(|m| m.version == ROLES_VERSION)
            .unwrap();
        let init = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../dev/postgres-init.sql"
        ));
        let from_migration = role_settings(&migration.sql);
        assert!(from_migration.len() >= 12, "{from_migration:?}");
        let from_init = role_settings(init);
        // 0029's roles are set the same way by both; a role added after it
        // (migrations run as lake_owner and cannot make roles) is set by
        // the init file alone.
        let (old, new): (BTreeSet<String>, BTreeSet<String>) = from_init
            .into_iter()
            .partition(|l| from_migration.iter().any(|m| same_role(m, l)));
        assert_eq!(from_migration, old);
        let purger: Vec<_> = new
            .iter()
            .filter(|l| same_role(l, "ALTER ROLE lake_purger "))
            .collect();
        assert_eq!(purger.len(), 3, "lake_purger timeouts: {new:?}");
        assert_eq!(
            purger.len(),
            new.len(),
            "settings for an unknown role: {new:?}"
        );
    }

    fn same_role(a: &str, b: &str) -> bool {
        let role = |l: &str| l.split_whitespace().nth(2).map(str::to_string);
        role(a) == role(b)
    }

    /// A table with account_id added after the purge migration must be
    /// reachable by lake_purger, or the purge stops (ADR-039).
    #[test]
    fn later_tenant_tables_are_covered_for_the_purger() {
        let purge = MIGRATOR
            .iter()
            .find(|m| m.version == PURGE_VERSION)
            .unwrap();
        assert!(purge.description.contains("account purge"));
        assert!(purge.sql.contains("CREATE FUNCTION lake_purger_cover()"));
        for m in MIGRATOR.iter().filter(|m| m.version > PURGE_VERSION) {
            let sql = m.sql.to_lowercase();
            let tenant = sql.contains("create table") && sql.contains("account_id");
            assert!(
                !tenant || sql.contains("select lake_purger_cover();"),
                "migration {} adds a table with account_id: end it with `SELECT lake_purger_cover();`",
                m.version
            );
        }
    }
}
