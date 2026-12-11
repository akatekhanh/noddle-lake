-- Metastore schema, version 2 (phase 2): workspaces and members, groups
-- (SCIM), catalog isolation and bindings, serving marts, agent job kinds,
-- and the scheduler role.
--
-- Tenant isolation (P-TENANT-01) stays as in version 1: account-level tables
-- are scoped by lake.account_id, workspace objects also by lake.workspace_id.
-- One exception, for the system actor that turns the queue: role
-- lake_scheduler (used only by the agent stream server and the lease
-- sweeper) reads and updates jobs and marts of every tenant, because a
-- data-plane agent claims jobs before any tenant is known.

CREATE TABLE workspaces (
    id          uuid PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    name        text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text NOT NULL,
    UNIQUE (account_id, name)
);

-- Source of the workspace member/admin tuples (admin_scopes.workspace).
CREATE TABLE workspace_members (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    principal     text NOT NULL,
    role          text NOT NULL CHECK (role IN ('MEMBER', 'WORKSPACE_ADMIN')),
    PRIMARY KEY (workspace_id, principal, role)
);

-- Account-level groups (identity.membership_ssot), provisioned by SCIM.
CREATE TABLE groups (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    display_name  text NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (account_id, display_name)
);

CREATE TABLE group_members (
    account_id  uuid NOT NULL REFERENCES accounts (id),
    group_id    uuid NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    principal   text NOT NULL,
    PRIMARY KEY (group_id, principal)
);

-- workspace_binding: isolation mode on the catalog, bindings per workspace.
ALTER TABLE catalogs
    ADD COLUMN isolation_mode text NOT NULL DEFAULT 'OPEN' CHECK (isolation_mode IN ('OPEN', 'ISOLATED'));

CREATE TABLE catalog_bindings (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    catalog_id    uuid NOT NULL REFERENCES catalogs (id) ON DELETE CASCADE,
    workspace_id  uuid NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    binding_type  text NOT NULL CHECK (binding_type IN ('BINDING_TYPE_READ_WRITE', 'BINDING_TYPE_READ_ONLY')),
    PRIMARY KEY (catalog_id, workspace_id)
);

-- Agent job kinds (agent.proto JobOffer.kind) and the completion summary.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export', 'sql', 'serve_copy'));
ALTER TABLE jobs ADD COLUMN result jsonb;
CREATE INDEX jobs_running_lease ON jobs (lease_expires_at) WHERE status = 'running';

-- Serving marts: names only; the data plane writes the copies (ADR-007).
CREATE TABLE marts (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL REFERENCES accounts (id),
    workspace_id        uuid NOT NULL REFERENCES workspaces (id),
    name                text NOT NULL,
    source_table_id     uuid NOT NULL,
    source_table        text NOT NULL,
    snapshot_id         bigint NOT NULL,
    served_snapshot_id  bigint,
    last_job_id         uuid NOT NULL REFERENCES jobs (id),
    created_by          text NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    refreshed_at        timestamptz,
    UNIQUE (workspace_id, name)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['workspaces', 'workspace_members', 'groups', 'group_members', 'catalog_bindings']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account()) WITH CHECK (account_id = lake_account())', t);
    END LOOP;
    ALTER TABLE marts ENABLE ROW LEVEL SECURITY;
    ALTER TABLE marts FORCE ROW LEVEL SECURITY;
    CREATE POLICY tenant ON marts
        USING (account_id = lake_account() AND workspace_id = lake_workspace())
        WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace());
END
$$;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_scheduler') THEN
        CREATE ROLE lake_scheduler NOLOGIN NOSUPERUSER NOBYPASSRLS;
    END IF;
END
$$;

DO $$
BEGIN
    EXECUTE format('GRANT lake_scheduler TO %I', current_user);
EXCEPTION WHEN others THEN
    NULL;
END
$$;

CREATE POLICY scheduler ON jobs TO lake_scheduler USING (true) WITH CHECK (true);
CREATE POLICY scheduler ON marts TO lake_scheduler USING (true) WITH CHECK (true);

GRANT SELECT, INSERT, UPDATE, DELETE ON workspaces, workspace_members, groups, group_members, catalog_bindings, marts TO lake_app;
GRANT SELECT, UPDATE ON jobs, marts TO lake_scheduler;
