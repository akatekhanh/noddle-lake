//! Database hardening (ADR-037 default, database per instance on a shared
//! server), run by `provision`, by `issue_login` on a database that missed
//! it, and by `reconcile` for databases made before it existed:
//!
//! - roles `<db>_owner`, `<db>_rw`, `<db>_ro` (NOLOGIN); the admin login is
//!   a member of each (INHERIT, SET) so it keeps acting as the owner;
//! - the database belongs to `<db>_owner`; PUBLIC loses CONNECT and
//!   TEMPORARY; `_rw` gets CONNECT and TEMPORARY, `_ro` CONNECT;
//! - per-database `statement_timeout` and
//!   `idle_in_transaction_session_timeout`;
//! - inside: `public` belongs to `<db>_owner` with nothing for PUBLIC, the
//!   groups get usage, and default privileges cover what the admin, the owner
//!   and `_rw` create later, so no grant is ever made to a login;
//! - logins issued before hardening (own CONNECT grant) join the matching
//!   group, so they keep working until they expire;
//! - sessions whose role may no longer connect are ended.
//!
//! Every step is idempotent. One advisory lock per database keeps two
//! hardenings of it from racing on the catalog.

use sqlx::{Connection, Executor, PgConnection};

use super::static_server::{DatabaseLimits, StaticServer};
use super::{pg_error, sqlstate};
use crate::domain::{DatabaseRoles, quote_ident, quote_literal};
use crate::ports::OltpError;

/// Schemas a login may use: everything but Postgres' own.
pub(super) const USER_SCHEMAS: &str = "SELECT nspname::text FROM pg_namespace \
     WHERE nspname NOT IN ('pg_catalog', 'information_schema') \
     AND nspname NOT LIKE 'pg\\_%'";

/// One database as the cluster catalog sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseState {
    pub database: String,
    pub owner: String,
    /// PUBLIC still holds a privilege on the database.
    pub public_access: bool,
    /// `false` while the instance is stopped (`set_connections`).
    pub allow_connections: bool,
    /// The database-wide settings, `name=value`.
    pub settings: Vec<String>,
    /// How many of its `_rw` / `_ro` groups exist (0 to 2).
    pub groups: i64,
}

/// What a database lacks, in words for an operator; empty when hardened.
pub fn gaps(state: &DatabaseState, roles: &DatabaseRoles, limits: &DatabaseLimits) -> Vec<String> {
    let mut gaps = Vec::new();
    if state.owner != roles.owner {
        gaps.push(format!("owned by {}", state.owner));
    }
    if state.public_access {
        gaps.push("PUBLIC can connect".to_string());
    }
    if state.groups < 2 {
        gaps.push("rw/ro groups missing".to_string());
    }
    for (name, value) in setting_pairs(limits) {
        if !state
            .settings
            .iter()
            .any(|s| *s == format!("{name}={value}"))
        {
            gaps.push(format!("{name} not {value}"));
        }
    }
    gaps
}

fn setting_pairs(limits: &DatabaseLimits) -> [(&'static str, &str); 2] {
    [
        ("statement_timeout", &limits.statement_timeout),
        (
            "idle_in_transaction_session_timeout",
            &limits.idle_in_transaction_session_timeout,
        ),
    ]
}

/// The catalog row behind `DatabaseState`; `$1` is a LIKE pattern on the
/// name (an exact name works too).
pub(super) const STATE_QUERY: &str = "SELECT d.datname::text, pg_get_userbyid(d.datdba)::text, \
     EXISTS (SELECT 1 FROM aclexplode(COALESCE(d.datacl, acldefault('d', d.datdba))) a \
             WHERE a.grantee = 0), \
     d.datallowconn, \
     COALESCE((SELECT s.setconfig FROM pg_db_role_setting s \
               WHERE s.setdatabase = d.oid AND s.setrole = 0), '{}'::text[]), \
     (SELECT count(*) FROM pg_roles r \
      WHERE r.rolname IN (d.datname || '_rw', d.datname || '_ro')) \
     FROM pg_database d WHERE d.datname LIKE $1 AND NOT d.datistemplate ORDER BY 1";

type StateRow = (String, String, bool, bool, Vec<String>, i64);

pub(super) fn state_of(row: StateRow) -> DatabaseState {
    let (database, owner, public_access, allow_connections, settings, groups) = row;
    DatabaseState {
        database,
        owner,
        public_access,
        allow_connections,
        settings,
        groups,
    }
}

/// Cluster-level statements, on the admin connection.
fn cluster_sql(database: &str, roles: &DatabaseRoles, limits: &DatabaseLimits) -> Vec<String> {
    let d = quote_ident(database);
    let (owner, rw, ro) = (
        quote_ident(&roles.owner),
        quote_ident(&roles.read_write),
        quote_ident(&roles.read_only),
    );
    let mut sql = vec![
        format!("GRANT {owner}, {rw}, {ro} TO CURRENT_USER WITH INHERIT TRUE, SET TRUE"),
        format!("ALTER DATABASE {d} OWNER TO {owner}"),
        format!("REVOKE ALL ON DATABASE {d} FROM PUBLIC"),
        format!("GRANT CONNECT, TEMPORARY ON DATABASE {d} TO {rw}"),
        format!("GRANT CONNECT ON DATABASE {d} TO {ro}"),
    ];
    for (name, value) in setting_pairs(limits) {
        sql.push(format!(
            "ALTER DATABASE {d} SET {name} = {}",
            quote_literal(value)
        ));
    }
    sql
}

/// Statements inside the database. `public` is false when the database has
/// no `public` schema.
fn database_sql(roles: &DatabaseRoles, public: bool) -> Vec<String> {
    let (owner, rw, ro) = (
        quote_ident(&roles.owner),
        quote_ident(&roles.read_write),
        quote_ident(&roles.read_only),
    );
    let mut sql = Vec::new();
    if public {
        sql.extend([
            "REVOKE ALL ON SCHEMA public FROM PUBLIC".to_string(),
            format!("ALTER SCHEMA public OWNER TO {owner}"),
        ]);
    }
    let read = [
        format!("GRANT SELECT ON TABLES TO {ro}"),
        format!("GRANT SELECT ON SEQUENCES TO {ro}"),
        format!("GRANT USAGE ON SCHEMAS TO {ro}"),
    ];
    let write = [
        format!(
            "GRANT SELECT, INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER ON TABLES TO {rw}"
        ),
        format!("GRANT USAGE, SELECT, UPDATE ON SEQUENCES TO {rw}"),
        format!("GRANT USAGE, CREATE ON SCHEMAS TO {rw}"),
    ];
    // Creators: the admin login itself (synced tables), the owner, and the
    // read-write group (what its logins create, as their session role).
    for creator in [String::new(), format!(" FOR ROLE {owner}")] {
        for grant in read.iter().chain(&write) {
            sql.push(format!("ALTER DEFAULT PRIVILEGES{creator} {grant}"));
        }
    }
    for grant in &read {
        sql.push(format!("ALTER DEFAULT PRIVILEGES FOR ROLE {rw} {grant}"));
    }
    sql
}

/// Grants on what one schema already holds, for one group.
pub(super) fn schema_grants(schema: &str, role: &str, write: bool) -> Vec<String> {
    let (s, r) = (quote_ident(schema), quote_ident(role));
    let mut sql = vec![
        format!("GRANT USAGE ON SCHEMA {s} TO {r}"),
        format!("GRANT SELECT ON ALL TABLES IN SCHEMA {s} TO {r}"),
        format!("GRANT SELECT ON ALL SEQUENCES IN SCHEMA {s} TO {r}"),
    ];
    if write {
        sql.extend([
            format!("GRANT CREATE ON SCHEMA {s} TO {r}"),
            format!(
                "GRANT INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER ON ALL TABLES IN SCHEMA {s} TO {r}"
            ),
            format!("GRANT USAGE, UPDATE ON ALL SEQUENCES IN SCHEMA {s} TO {r}"),
        ]);
    }
    sql
}

pub(super) async fn run_all(
    conn: &mut PgConnection,
    step: &'static str,
    sql: &[String],
) -> Result<(), OltpError> {
    for statement in sql {
        conn.execute(statement.as_str())
            .await
            .map_err(pg_error(step))?;
    }
    Ok(())
}

/// Like `run_all`, but a statement the admin may not run (42501: an object
/// it neither owns nor reaches, such as one the operator made) is skipped.
pub(super) async fn run_tolerant(
    conn: &mut PgConnection,
    step: &'static str,
    sql: &[String],
) -> Result<(), OltpError> {
    for statement in sql {
        match conn.execute(statement.as_str()).await {
            Err(e) if sqlstate(&e).as_deref() == Some("42501") => {
                tracing::debug!(step, "skipped a grant the admin login may not make");
            }
            other => other.map(drop).map_err(pg_error(step))?,
        }
    }
    Ok(())
}

/// Grant every user schema's existing objects to both groups (objects made
/// before the default privileges, by older logins or by hand).
pub(super) async fn grant_existing(
    db: &mut PgConnection,
    roles: &DatabaseRoles,
) -> Result<(), OltpError> {
    let schemas: Vec<String> = sqlx::query_scalar(USER_SCHEMAS)
        .fetch_all(&mut *db)
        .await
        .map_err(pg_error("list the database's schemas"))?;
    for schema in schemas {
        let mut sql = schema_grants(&schema, &roles.read_only, false);
        sql.extend(schema_grants(&schema, &roles.read_write, true));
        run_tolerant(db, "grant existing objects to the groups", &sql).await?;
    }
    Ok(())
}

impl StaticServer {
    /// The catalog state of one database; None when it does not exist.
    pub(super) async fn state(
        &self,
        admin: &mut PgConnection,
        database: &str,
    ) -> Result<Option<DatabaseState>, OltpError> {
        let pattern = database.replace('_', "\\_");
        let row: Option<StateRow> = sqlx::query_as(STATE_QUERY)
            .bind(pattern)
            .fetch_optional(&mut *admin)
            .await
            .map_err(pg_error("read the database's state"))?;
        Ok(row.map(state_of))
    }

    /// Harden `database` (see the module docs). A stopped database gets the
    /// cluster-level steps only; the rest waits for the next run.
    pub(super) async fn harden(
        &self,
        admin: &mut PgConnection,
        database: &str,
        roles: &DatabaseRoles,
    ) -> Result<(), OltpError> {
        let key = format!("noddle.oltp.harden:{database}");
        sqlx::query("SELECT pg_advisory_lock(hashtext($1))")
            .bind(&key)
            .execute(&mut *admin)
            .await
            .map_err(pg_error("lock the database's hardening"))?;
        let result = self.harden_locked(admin, database, roles).await;
        let _ = sqlx::query("SELECT pg_advisory_unlock(hashtext($1))")
            .bind(&key)
            .execute(&mut *admin)
            .await;
        result
    }

    async fn harden_locked(
        &self,
        admin: &mut PgConnection,
        database: &str,
        roles: &DatabaseRoles,
    ) -> Result<(), OltpError> {
        let Some(state) = self.state(admin, database).await? else {
            return Err(OltpError::Unavailable(
                "harden the database: SQLSTATE 3D000".into(),
            ));
        };
        self.ensure_roles(admin, roles).await?;
        let sql = cluster_sql(database, roles, &self.config.limits);
        match run_all(admin, "harden the database", &sql).await {
            // Still owned by another role (made by the superuser before
            // this login existed): dev/oltp-roles.sh hands it over first.
            Err(OltpError::Refused(m)) if m.contains("42501") => {
                return Err(OltpError::Refused(format!(
                    "harden the database: the admin login cannot take it over from {} (SQLSTATE 42501)",
                    state.owner
                )));
            }
            other => other?,
        }
        self.adopt_direct_logins(admin, database, roles).await?;
        if state.allow_connections {
            let mut db = self.connect_to(database).await?;
            let public: bool = sqlx::query_scalar("SELECT to_regnamespace('public') IS NOT NULL")
                .fetch_one(&mut db)
                .await
                .map_err(pg_error("look up the public schema"))?;
            run_all(
                &mut db,
                "harden inside the database",
                &database_sql(roles, public),
            )
            .await?;
            grant_existing(&mut db, roles).await?;
            let _ = db.close().await;
        }
        self.end_foreign_sessions(admin, database).await
    }

    /// Create the three roles when missing; refuse a same-named role that
    /// could log in or holds a cluster-wide attribute.
    async fn ensure_roles(
        &self,
        admin: &mut PgConnection,
        roles: &DatabaseRoles,
    ) -> Result<(), OltpError> {
        let names: Vec<String> = roles.all().iter().map(|r| r.to_string()).collect();
        let found: Vec<(String, bool)> = sqlx::query_as(
            "SELECT rolname::text, rolcanlogin OR rolsuper OR rolcreaterole OR rolcreatedb \
             OR rolreplication OR rolbypassrls FROM pg_roles WHERE rolname = ANY($1)",
        )
        .bind(&names)
        .fetch_all(&mut *admin)
        .await
        .map_err(pg_error("look up the database's roles"))?;
        if found.iter().any(|(_, risky)| *risky) {
            return Err(OltpError::Refused(
                "a role named after the database can log in or has cluster privileges".into(),
            ));
        }
        for name in names {
            if found.iter().any(|(n, _)| *n == name) {
                continue;
            }
            let create = format!("CREATE ROLE {} NOLOGIN", quote_ident(&name));
            match admin.execute(create.as_str()).await {
                // Created meanwhile (duplicate_object).
                Err(e) if sqlstate(&e).as_deref() == Some("42710") => {}
                other => other
                    .map(drop)
                    .map_err(pg_error("create the database's roles"))?,
            }
        }
        Ok(())
    }

    /// Logins issued before hardening hold their own CONNECT grant and
    /// relied on PUBLIC for `public`; they join the group that matches
    /// (TEMPORARY meant read-write) so they keep working until they expire.
    async fn adopt_direct_logins(
        &self,
        admin: &mut PgConnection,
        database: &str,
        roles: &DatabaseRoles,
    ) -> Result<(), OltpError> {
        let groups: Vec<String> = roles.all().iter().map(|r| r.to_string()).collect();
        let logins: Vec<(String, bool)> = sqlx::query_as(
            "SELECT r.rolname::text, bool_or(a.privilege_type = 'TEMPORARY') \
             FROM pg_database d CROSS JOIN LATERAL aclexplode(d.datacl) a \
             JOIN pg_roles r ON r.oid = a.grantee \
             WHERE d.datname = $1 AND r.rolcanlogin AND NOT r.rolsuper \
             AND r.rolname <> current_user AND r.rolname <> ALL($2) \
             AND NOT EXISTS (SELECT 1 FROM pg_auth_members m JOIN pg_roles g ON g.oid = m.roleid \
                             WHERE m.member = r.oid AND g.rolname = ANY($2)) \
             GROUP BY 1",
        )
        .bind(database)
        .bind(&groups)
        .fetch_all(&mut *admin)
        .await
        .map_err(pg_error("list the database's earlier logins"))?;
        let sql: Vec<String> = logins
            .iter()
            .map(|(login, write)| {
                format!(
                    "GRANT {} TO {} WITH INHERIT TRUE",
                    quote_ident(roles.group(*write)),
                    quote_ident(login)
                )
            })
            .collect();
        run_tolerant(admin, "move earlier logins into the groups", &sql).await
    }

    /// End the sessions on `database` of roles that may no longer connect
    /// (another tenant's logins, once PUBLIC lost CONNECT).
    async fn end_foreign_sessions(
        &self,
        admin: &mut PgConnection,
        database: &str,
    ) -> Result<(), OltpError> {
        sqlx::query(
            "SELECT pg_terminate_backend(a.pid) FROM pg_stat_activity a \
             JOIN pg_roles r ON r.oid = a.usesysid \
             WHERE a.datname = $1 AND a.pid <> pg_backend_pid() \
             AND NOT has_database_privilege(r.oid, a.datname, 'CONNECT')",
        )
        .bind(database)
        .execute(&mut *admin)
        .await
        .map(drop)
        .map_err(pg_error("end sessions that may no longer connect"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles() -> DatabaseRoles {
        DatabaseRoles::of("db_1").unwrap()
    }

    #[test]
    fn cluster_steps_revoke_public_and_set_limits() {
        let sql = cluster_sql("db_1", &roles(), &DatabaseLimits::default()).join(";\n");
        assert!(sql.contains("ALTER DATABASE \"db_1\" OWNER TO \"db_1_owner\""));
        assert!(sql.contains("REVOKE ALL ON DATABASE \"db_1\" FROM PUBLIC"));
        assert!(sql.contains("GRANT CONNECT, TEMPORARY ON DATABASE \"db_1\" TO \"db_1_rw\""));
        assert!(sql.contains("GRANT CONNECT ON DATABASE \"db_1\" TO \"db_1_ro\""));
        assert!(sql.contains("SET statement_timeout = '60s'"));
        assert!(sql.contains("SET idle_in_transaction_session_timeout = '5min'"));
        // The owner change needs the admin to be able to SET ROLE to it.
        let first = cluster_sql("db_1", &roles(), &DatabaseLimits::default())[0].clone();
        assert!(
            first.starts_with("GRANT \"db_1_owner\", \"db_1_rw\", \"db_1_ro\" TO CURRENT_USER")
        );
    }

    #[test]
    fn database_steps_cover_later_objects_and_never_give_ro_writes() {
        let sql = database_sql(&roles(), true);
        assert_eq!(sql[0], "REVOKE ALL ON SCHEMA public FROM PUBLIC");
        let ro: Vec<&String> = sql.iter().filter(|s| s.ends_with("\"db_1_ro\"")).collect();
        assert!(
            ro.iter()
                .all(|s| !s.contains("INSERT") && !s.contains("CREATE"))
        );
        assert!(
            sql.iter()
                .any(|s| s.starts_with("ALTER DEFAULT PRIVILEGES FOR ROLE \"db_1_rw\""))
        );
        assert!(
            sql.iter()
                .any(|s| s.starts_with("ALTER DEFAULT PRIVILEGES GRANT SELECT, INSERT"))
        );
        assert!(
            !database_sql(&roles(), false)
                .iter()
                .any(|s| s.contains("SCHEMA public"))
        );
        let read = schema_grants("app", "g", false).join(";");
        assert!(read.contains("GRANT SELECT ON ALL TABLES IN SCHEMA \"app\" TO \"g\""));
        assert!(!read.contains("INSERT") && !read.contains("CREATE"));
    }

    #[test]
    fn gaps_name_what_is_missing() {
        let limits = DatabaseLimits::default();
        let mut state = DatabaseState {
            database: "db_1".into(),
            owner: "oltp_admin".into(),
            public_access: true,
            allow_connections: true,
            settings: vec![],
            groups: 0,
        };
        assert_eq!(gaps(&state, &roles(), &limits).len(), 5);
        state.owner = "db_1_owner".into();
        state.public_access = false;
        state.groups = 2;
        state.settings = vec![
            "statement_timeout=60s".into(),
            "idle_in_transaction_session_timeout=5min".into(),
        ];
        assert!(gaps(&state, &roles(), &limits).is_empty());
    }
}
