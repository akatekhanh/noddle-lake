-- Metastore schema, version 29 (ADR-036 default; DBA review F1, F8): login
-- roles per service, every object owned by lake_owner, per-role timeouts and
-- no privilege left to PUBLIC.
--
-- Roles (cluster-wide):
--   lake_owner      NOLOGIN. Owns every object of this database. NOBYPASSRLS:
--                   every data migration so far lifts FORCE ROW LEVEL SECURITY
--                   on the tables it touches, and a table's owner is exempt from
--                   row-level security that is not forced.
--   lake_migrator   Migrations (LAKE_MIGRATE_DATABASE_URL). Member of lake_owner
--                   with INHERIT FALSE, SET TRUE: it migrates after SET ROLE
--                   lake_owner, so ownership is only ever used deliberately.
--   lake_app, lake_scheduler, lake_platform
--                   The runtime pools (LAKE_DATABASE_URL_APP, _SCHEDULER,
--                   _PLATFORM) log in as these: NOSUPERUSER, NOBYPASSRLS,
--                   NOINHERIT, member of nothing, so there is no role to SET
--                   ROLE to and RESET ROLE gains nothing (P-DATA-01).
--
-- Roles are created here NOLOGIN, and only when this runs as a superuser (the
-- dev stack before dev/db-roles.sh, test and e2e databases): a migration never
-- holds a password. dev/postgres-init.sql (fresh volume) and dev/db-roles.sh
-- (existing volume) give the login roles LOGIN and their passwords. Run as
-- lake_migrator (SET ROLE lake_owner) this file expects the roles to exist and
-- does the per-database part only. The role settings below must equal
-- dev/postgres-init.sql (unit test in adapters/postgres/migrate.rs).
--
-- Later migrations never create roles (lake_owner cannot): a new role goes to
-- dev/postgres-init.sql and the superuser block of its migration. They grant
-- explicitly: new functions get no PUBLIC EXECUTE (default privileges below).

DO $$
DECLARE
    r text;
BEGIN
    IF current_setting('is_superuser') <> 'on' THEN
        FOREACH r IN ARRAY ARRAY['lake_owner', 'lake_migrator', 'lake_app', 'lake_scheduler', 'lake_platform']
        LOOP
            IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) THEN
                RAISE EXCEPTION 'role % is missing: run dev/db-roles.sh (as the cluster superuser)', r;
            END IF;
        END LOOP;
        RETURN;
    END IF;
    -- pg_authid is shared: this lock serialises the role changes of
    -- migrations running in several databases of the cluster at once.
    LOCK TABLE pg_catalog.pg_authid IN SHARE ROW EXCLUSIVE MODE;
    FOREACH r IN ARRAY ARRAY['lake_owner', 'lake_migrator', 'lake_app', 'lake_scheduler', 'lake_platform']
    LOOP
        IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) THEN
            EXECUTE format('CREATE ROLE %I NOLOGIN', r);
        END IF;
    END LOOP;
    ALTER ROLE lake_owner NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION;
    ALTER ROLE lake_migrator NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION;
    ALTER ROLE lake_app NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
    ALTER ROLE lake_scheduler NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
    ALTER ROLE lake_platform NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
    GRANT lake_owner TO lake_migrator WITH INHERIT FALSE, SET TRUE;

    -- Timeouts on the role, so they hold whatever code path logs in.
    ALTER ROLE lake_migrator SET lock_timeout = '5s';
    ALTER ROLE lake_migrator SET statement_timeout = '0';
    ALTER ROLE lake_migrator SET idle_in_transaction_session_timeout = '60s';
    ALTER ROLE lake_app SET statement_timeout = '15s';
    ALTER ROLE lake_app SET lock_timeout = '3s';
    ALTER ROLE lake_app SET idle_in_transaction_session_timeout = '30s';
    ALTER ROLE lake_scheduler SET statement_timeout = '60s';
    ALTER ROLE lake_scheduler SET lock_timeout = '5s';
    ALTER ROLE lake_scheduler SET idle_in_transaction_session_timeout = '60s';
    ALTER ROLE lake_platform SET statement_timeout = '15s';
    ALTER ROLE lake_platform SET lock_timeout = '3s';
    ALTER ROLE lake_platform SET idle_in_transaction_session_timeout = '30s';
END
$$;

-- Ownership: the database, then every relation, routine and schema of the
-- schemas public and platform (_sqlx_migrations included). Sequences owned by
-- a column follow their table. As lake_owner this is a no-op on a database it
-- created; objects of another owner (made by a superuser before the roles
-- existed) are adopted by dev/db-roles.sh first.
DO $$
DECLARE
    o record;
    super boolean := current_setting('is_superuser') = 'on';
BEGIN
    IF super THEN
        EXECUTE format('ALTER DATABASE %I OWNER TO lake_owner', current_database());
    END IF;
    IF NOT super AND (
        EXISTS (SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                WHERE n.nspname IN ('public', 'platform') AND c.relowner <> 'lake_owner'::regrole)
        OR EXISTS (SELECT 1 FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
                   WHERE n.nspname IN ('public', 'platform') AND p.proowner <> 'lake_owner'::regrole))
    THEN
        RAISE EXCEPTION 'objects of database % are owned by another role: run dev/db-roles.sh', current_database();
    END IF;
    FOR o IN
        SELECT c.oid::regclass AS name,
               CASE c.relkind WHEN 'S' THEN 'SEQUENCE' WHEN 'v' THEN 'VIEW'
                              WHEN 'm' THEN 'MATERIALIZED VIEW' WHEN 'f' THEN 'FOREIGN TABLE'
                              ELSE 'TABLE' END AS kind
        FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname IN ('public', 'platform')
          AND c.relkind IN ('r', 'p', 'v', 'm', 'f', 'S')
          AND c.relowner <> 'lake_owner'::regrole
          AND NOT (c.relkind = 'S' AND EXISTS (
              SELECT 1 FROM pg_depend d
              WHERE d.classid = 'pg_class'::regclass AND d.objid = c.oid AND d.deptype IN ('a', 'i')))
    LOOP
        EXECUTE format('ALTER %s %s OWNER TO lake_owner', o.kind, o.name);
    END LOOP;
    FOR o IN
        SELECT p.oid::regprocedure AS name
        FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
        WHERE n.nspname IN ('public', 'platform') AND p.proowner <> 'lake_owner'::regrole
    LOOP
        EXECUTE format('ALTER ROUTINE %s OWNER TO lake_owner', o.name);
    END LOOP;
    IF EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = 'platform' AND nspowner <> 'lake_owner'::regrole) THEN
        ALTER SCHEMA platform OWNER TO lake_owner;
    END IF;
END
$$;

-- Nothing for PUBLIC: connecting takes a grant (openfga_owner and other
-- databases' logins cannot reach this one), and so does every object.
DO $$
BEGIN
    EXECUTE format('REVOKE ALL ON DATABASE %I FROM PUBLIC', current_database());
    EXECUTE format('GRANT CONNECT ON DATABASE %I TO lake_migrator, lake_app, lake_scheduler, lake_platform',
                   current_database());
END
$$;

REVOKE ALL ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO lake_app, lake_scheduler, lake_platform;
REVOKE ALL ON ALL TABLES IN SCHEMA public, platform FROM PUBLIC;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA public, platform FROM PUBLIC;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA public, platform FROM PUBLIC;
-- Tenant policies call lake_account() and lake_workspace() as the querying
-- role, and triggers run as it: every runtime role keeps EXECUTE on the
-- functions it had through PUBLIC.
GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO lake_app, lake_scheduler, lake_platform;
ALTER DEFAULT PRIVILEGES FOR ROLE lake_owner REVOKE EXECUTE ON FUNCTIONS FROM PUBLIC;

-- A runtime process without LAKE_DEV_AUTO_MIGRATE checks that the schema is
-- current before it serves (adapters/postgres/migrate.rs).
GRANT SELECT ON _sqlx_migrations TO lake_app;
