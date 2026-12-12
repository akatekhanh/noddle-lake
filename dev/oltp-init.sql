-- OLTP cluster roles (ADR-037 default, hardened). Idempotent: the postgres
-- image runs it once on a fresh volume (docker-entrypoint-initdb.d), and
-- dev/oltp-roles.sh runs it again on an existing one. Runs as the bootstrap
-- superuser (POSTGRES_USER, the operator's login), on the postgres database.
--
-- lake_oltp_admin is the OltpProvider's admin login (agent, query gateway,
-- lake-oltp-reconcile): NOSUPERUSER with CREATEDB, CREATEROLE and
-- REPLICATION (change feeds). On PG16+ CREATEROLE manages only the roles it
-- created, or was granted ADMIN on below. Its password comes from the
-- environment (LAKE_OLTP_ADMIN_PASSWORD) and is never echoed.

\set ON_ERROR_STOP on
\set admin_password ''
\getenv admin_password LAKE_OLTP_ADMIN_PASSWORD
SELECT :'admin_password' <> '' AS has_password \gset
\if :has_password
\else
  DO $$ BEGIN RAISE EXCEPTION 'LAKE_OLTP_ADMIN_PASSWORD is not set'; END $$;
\endif

SELECT 'CREATE ROLE lake_oltp_admin LOGIN'
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_oltp_admin') \gexec

ALTER ROLE lake_oltp_admin LOGIN NOSUPERUSER CREATEDB CREATEROLE REPLICATION
  NOBYPASSRLS INHERIT PASSWORD :'admin_password';

-- Per-database defaults (statement_timeout, idle_in_transaction) bound
-- tenant sessions; the admin's own loads, dumps and change-feed snapshots
-- may run longer (a role setting overrides a database setting).
ALTER ROLE lake_oltp_admin SET statement_timeout = 0;
ALTER ROLE lake_oltp_admin SET idle_in_transaction_session_timeout = 0;

-- Stop, drop and login expiry end other sessions.
SELECT 'GRANT pg_signal_backend TO lake_oltp_admin'
WHERE NOT pg_has_role('lake_oltp_admin', 'pg_signal_backend', 'MEMBER') \gexec

-- Roles made before this login existed (issued logins nl_*, per-database
-- owner/rw/ro groups): ADMIN so it can grant and drop them, INHERIT and SET
-- so it can hand over and reach what they own.
SELECT format('GRANT %I TO lake_oltp_admin WITH ADMIN TRUE, INHERIT TRUE, SET TRUE', r.rolname)
FROM pg_roles r
WHERE (r.rolname LIKE 'nl\_%' OR r.rolname ~ '^db_[a-z0-9_]+_(owner|rw|ro)$')
  AND NOT r.rolsuper
  AND NOT EXISTS (
    SELECT 1 FROM pg_auth_members m
    WHERE m.roleid = r.oid
      AND m.member = 'lake_oltp_admin'::regrole
      AND m.admin_option AND m.inherit_option AND m.set_option
  ) \gexec

-- Tenant logins reach their own db_* only (each one's PUBLIC grants are
-- revoked at provision); the maintenance databases are closed to them too.
REVOKE CONNECT, TEMPORARY ON DATABASE postgres FROM PUBLIC;
GRANT CONNECT, TEMPORARY ON DATABASE postgres TO lake_oltp_admin;
REVOKE CONNECT ON DATABASE template1 FROM PUBLIC;
