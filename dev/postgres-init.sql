-- Control-plane Postgres roles and databases (ADR-036 default; DB1).
-- Idempotent: the postgres image runs it once on a fresh volume
-- (docker-entrypoint-initdb.d, connected to POSTGRES_DB metastore), and
-- dev/db-roles.sh runs it again on an existing one. Runs as the bootstrap
-- superuser lake (POSTGRES_USER), which stays a bootstrap-only login.
--
--   lake_owner      NOLOGIN, NOBYPASSRLS; owns every metastore database and
--                   its objects (migration 0029)
--   lake_migrator   migrations: SET ROLE lake_owner (INHERIT FALSE, SET TRUE)
--   lake_app, lake_scheduler, lake_platform
--                   the metastore's runtime pools: NOINHERIT, member of nothing
--   lake_purger     the account purge (ADR-039, migration 0033): NOINHERIT,
--                   member of nothing, one account's rows through policy purger
--   openfga_owner   OpenFGA: owns database openfga and nothing else
--
-- Each login gets LOGIN and its password only when the password is in the
-- environment (LAKE_PG_MIGRATOR_PASSWORD, LAKE_PG_APP_PASSWORD,
-- LAKE_PG_SCHEDULER_PASSWORD, LAKE_PG_PLATFORM_PASSWORD,
-- LAKE_PG_PURGER_PASSWORD, LAKE_PG_OPENFGA_PASSWORD); without one the role stays as it is (NOLOGIN when
-- new) and its service keeps the superuser fallback. No value is echoed.
-- The role settings must equal migration 0029 (unit test in the metastore);
-- lake_purger came later and is set here only (migrations cannot make roles).

\set ON_ERROR_STOP on

SELECT format('CREATE ROLE %I NOLOGIN', r)
FROM unnest(ARRAY['lake_owner', 'lake_migrator', 'lake_app', 'lake_scheduler', 'lake_platform',
                  'lake_purger', 'openfga_owner']) AS r
WHERE NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = r) \gexec

ALTER ROLE lake_owner NOLOGIN NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION;
ALTER ROLE lake_migrator NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION;
ALTER ROLE lake_app NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
ALTER ROLE lake_scheduler NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
ALTER ROLE lake_platform NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
ALTER ROLE lake_purger NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
ALTER ROLE openfga_owner NOSUPERUSER NOBYPASSRLS NOCREATEDB NOCREATEROLE NOREPLICATION NOINHERIT;
GRANT lake_owner TO lake_migrator WITH INHERIT FALSE, SET TRUE;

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
-- The purge deletes in batches of 5000 rows, one transaction each.
ALTER ROLE lake_purger SET statement_timeout = '60s';
ALTER ROLE lake_purger SET lock_timeout = '5s';
ALTER ROLE lake_purger SET idle_in_transaction_session_timeout = '60s';
-- OpenFGA answers within its own 3 s request deadline; openfga-migrate
-- lifts the statement timeout in its connection string (dev/compose.yaml).
ALTER ROLE openfga_owner SET statement_timeout = '5s';
ALTER ROLE openfga_owner SET lock_timeout = '3s';
ALTER ROLE openfga_owner SET idle_in_transaction_session_timeout = '60s';

-- Logins: one psql variable per role, empty when its password is unset.
\set pw_migrator ''
\set pw_app ''
\set pw_scheduler ''
\set pw_platform ''
\set pw_purger ''
\set pw_openfga ''
\getenv pw_migrator LAKE_PG_MIGRATOR_PASSWORD
\getenv pw_app LAKE_PG_APP_PASSWORD
\getenv pw_scheduler LAKE_PG_SCHEDULER_PASSWORD
\getenv pw_platform LAKE_PG_PLATFORM_PASSWORD
\getenv pw_purger LAKE_PG_PURGER_PASSWORD
\getenv pw_openfga LAKE_PG_OPENFGA_PASSWORD
SELECT :'pw_migrator' <> '' AS has_migrator, :'pw_app' <> '' AS has_app,
       :'pw_scheduler' <> '' AS has_scheduler, :'pw_platform' <> '' AS has_platform,
       :'pw_purger' <> '' AS has_purger,
       :'pw_openfga' <> '' AS has_openfga \gset
\if :has_migrator
ALTER ROLE lake_migrator LOGIN PASSWORD :'pw_migrator';
\endif
\if :has_app
ALTER ROLE lake_app LOGIN PASSWORD :'pw_app';
\endif
\if :has_scheduler
ALTER ROLE lake_scheduler LOGIN PASSWORD :'pw_scheduler';
\endif
\if :has_platform
ALTER ROLE lake_platform LOGIN PASSWORD :'pw_platform';
\endif
\if :has_purger
ALTER ROLE lake_purger LOGIN PASSWORD :'pw_purger';
\endif
\if :has_openfga
ALTER ROLE openfga_owner LOGIN PASSWORD :'pw_openfga';
\endif
\unset pw_migrator
\unset pw_app
\unset pw_scheduler
\unset pw_platform
\unset pw_purger
\unset pw_openfga

-- One database per service (ADR-015): OpenFGA owns its own.
SELECT 'CREATE DATABASE openfga OWNER openfga_owner'
WHERE NOT EXISTS (SELECT 1 FROM pg_database WHERE datname = 'openfga') \gexec
ALTER DATABASE openfga OWNER TO openfga_owner;
REVOKE ALL ON DATABASE openfga FROM PUBLIC;
GRANT CONNECT ON DATABASE openfga TO openfga_owner;

-- Metastore databases (dev, byoc, test, e2e): owned by lake_owner, reached
-- by the metastore's logins only. Migration 0029 hands over their objects;
-- dev/db-roles.sh adopts the ones made before it.
SELECT format('ALTER DATABASE %I OWNER TO lake_owner', d.datname)
FROM pg_database d
WHERE d.datname ~ '^metastore(_[a-z0-9_]+)?$' AND d.datdba <> 'lake_owner'::regrole \gexec
SELECT format('REVOKE ALL ON DATABASE %I FROM PUBLIC', d.datname),
       format('GRANT CONNECT ON DATABASE %I TO lake_migrator, lake_app, lake_scheduler, lake_platform, '
              'lake_purger', d.datname)
FROM pg_database d
WHERE d.datname ~ '^metastore(_[a-z0-9_]+)?$' \gexec

-- The maintenance database is the superuser's.
REVOKE CONNECT, TEMPORARY ON DATABASE postgres FROM PUBLIC;

