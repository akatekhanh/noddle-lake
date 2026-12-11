-- Metastore schema, version 1 (ADR-015). Migrations are append-only: never edit
-- a released file, add the next one.
--
-- Tenant isolation (P-TENANT-01): every tenant table carries account_id and is
-- under FORCE ROW LEVEL SECURITY keyed on the per-transaction settings
-- lake.account_id (and lake.workspace_id for workspace objects). The service
-- runs every query as the non-superuser role lake_app (SET ROLE on connect),
-- because superusers bypass row-level security even when it is forced.

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_app') THEN
        CREATE ROLE lake_app NOLOGIN NOSUPERUSER NOBYPASSRLS;
    END IF;
END
$$;

DO $$
BEGIN
    EXECUTE format('GRANT lake_app TO %I', current_user);
EXCEPTION WHEN others THEN
    NULL;
END
$$;

CREATE FUNCTION lake_account() RETURNS uuid
    LANGUAGE sql STABLE
    AS $$ SELECT nullif(current_setting('lake.account_id', true), '')::uuid $$;

CREATE FUNCTION lake_workspace() RETURNS uuid
    LANGUAGE sql STABLE
    AS $$ SELECT nullif(current_setting('lake.workspace_id', true), '')::uuid $$;

-- Accounts are the tenant registry itself, so they are not tenant-scoped.
CREATE TABLE accounts (
    id          uuid PRIMARY KEY,
    name        text NOT NULL UNIQUE,
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE metastores (
    id          uuid PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    name        text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (account_id, name)
);

CREATE TABLE catalogs (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    metastore_id  uuid NOT NULL REFERENCES metastores (id),
    name          text NOT NULL,
    comment       text,
    properties    jsonb NOT NULL DEFAULT '{}',
    storage_root  text NOT NULL,
    owner         text NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    created_by    text NOT NULL,
    updated_at    timestamptz,
    updated_by    text,
    UNIQUE (metastore_id, name)
);

CREATE TABLE schemas (
    id          uuid PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    catalog_id  uuid NOT NULL REFERENCES catalogs (id),
    name        text NOT NULL,
    comment     text,
    properties  jsonb NOT NULL DEFAULT '{}',
    owner       text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text NOT NULL,
    updated_at  timestamptz,
    updated_by  text,
    UNIQUE (catalog_id, name)
);

-- state 'staged' = an Iceberg stage-create whose first commit has not landed;
-- staged rows are invisible to every read path.
CREATE TABLE tables (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL REFERENCES accounts (id),
    schema_id           uuid NOT NULL REFERENCES schemas (id),
    name                text NOT NULL,
    table_type          text NOT NULL DEFAULT 'MANAGED',
    data_source_format  text NOT NULL DEFAULT 'ICEBERG',
    storage_location    text NOT NULL,
    comment             text,
    properties          jsonb NOT NULL DEFAULT '{}',
    owner               text NOT NULL,
    state               text NOT NULL DEFAULT 'active' CHECK (state IN ('staged', 'active')),
    metadata_location   text,
    metadata            jsonb,
    version             bigint NOT NULL DEFAULT 0,
    created_at          timestamptz NOT NULL DEFAULT now(),
    created_by          text NOT NULL,
    updated_at          timestamptz,
    updated_by          text,
    UNIQUE (schema_id, name)
);

-- The metastore is the source of truth for grants (P-SOT-02); OpenFGA tuples
-- are derived from these rows through the outbox.
CREATE TABLE grants (
    account_id      uuid NOT NULL REFERENCES accounts (id),
    securable_type  text NOT NULL,
    securable_id    uuid NOT NULL,
    principal       text NOT NULL,
    privilege       text NOT NULL,
    granted_by      text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (securable_type, securable_id, principal, privilege)
);

-- Ordered tuple operations, committed with the rows they derive from and
-- applied to OpenFGA by the relay in id order.
CREATE TABLE fga_outbox (
    id          bigserial PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    batch_id    uuid NOT NULL,
    op          text NOT NULL CHECK (op IN ('write', 'delete')),
    fga_user    text NOT NULL,
    relation    text NOT NULL,
    object      text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    applied_at  timestamptz
);
CREATE INDEX fga_outbox_pending ON fga_outbox (account_id, id) WHERE applied_at IS NULL;

-- Jobs follow business-spec state_machine.
CREATE TABLE jobs (
    id                uuid PRIMARY KEY,
    account_id        uuid NOT NULL REFERENCES accounts (id),
    workspace_id      uuid NOT NULL,
    kind              text NOT NULL CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export')),
    status            text NOT NULL DEFAULT 'pending'
                      CHECK (status IN ('pending', 'running', 'succeeded', 'failed', 'cancelled')),
    owner             text NOT NULL,
    run_as            text NOT NULL,
    payload           jsonb NOT NULL DEFAULT '{}',
    attempt           integer NOT NULL DEFAULT 0,
    max_attempts      integer NOT NULL DEFAULT 3 CHECK (max_attempts >= 1),
    claimed_by        text,
    lease_expires_at  timestamptz,
    error             text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    finished_at       timestamptz
);
CREATE INDEX jobs_pending ON jobs (account_id, workspace_id, created_at) WHERE status = 'pending';

-- Job ACL rows (workspace_objects levels), source of the job g_* tuples.
CREATE TABLE job_acl (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL,
    job_id        uuid NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    principal     text NOT NULL,
    level         text NOT NULL CHECK (level IN ('CAN_VIEW', 'CAN_MANAGE_RUN', 'CAN_MANAGE')),
    PRIMARY KEY (job_id, principal, level)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['metastores', 'catalogs', 'schemas', 'tables', 'grants', 'fga_outbox']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account()) WITH CHECK (account_id = lake_account())', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['jobs', 'job_acl']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT ON accounts TO lake_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON metastores, catalogs, schemas, tables, grants, fga_outbox, jobs, job_acl TO lake_app;
GRANT USAGE ON SEQUENCE fga_outbox_id_seq TO lake_app;
GRANT EXECUTE ON FUNCTION lake_account(), lake_workspace() TO lake_app;
