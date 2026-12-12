-- Metastore schema, version 9 (phase 5, ADR-024): SaaS tenancy.
--
-- 1. accounts becomes the tenant registry the platform plane manages:
--    status, mode, region, quotas, products, add-on engines, the account's
--    own OpenFGA store, its default workspace, the first admin, and for a
--    byoc account its deployment token (a SHA-256 hash, never the token) and
--    what its deployment last reported. accounts stays outside row-level
--    security: it is the registry itself and holds no customer data.
-- 2. metastores get their admin (owner), region, storage root and the
--    external-access switch (openapi MetastoreInfo).
-- 3. Data planes and their agents (business-spec tenancy.data_planes, R-11):
--    the platform's managed plane has no account; a customer plane belongs
--    to one account. Agent identities (certificate CNs) are unique on the
--    platform, revoked ones included. Account-scoped under FORCE ROW LEVEL
--    SECURITY like every tenant table; the scheduler role sees them all,
--    because an agent connects before any tenant is known.
-- 4. Every workspace runs on one data plane (workspaces.data_plane_id).
--
-- Every new column is nullable or has a default, so a metastore of the
-- previous version keeps working on this schema while it is replaced.

ALTER TABLE accounts
    ADD COLUMN display_name text,
    ADD COLUMN status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended')),
    ADD COLUMN suspended_at timestamptz,
    ADD COLUMN deployment_mode text NOT NULL DEFAULT 'saas'
        CHECK (deployment_mode IN ('saas', 'hybrid', 'byoc')),
    ADD COLUMN region text,
    ADD COLUMN first_admin text,
    ADD COLUMN max_workspaces integer NOT NULL DEFAULT 10 CHECK (max_workspaces >= 0),
    ADD COLUMN workspace_creations_per_day integer NOT NULL DEFAULT 5
        CHECK (workspace_creations_per_day >= 0),
    ADD COLUMN products text[] NOT NULL DEFAULT '{lakehouse,ai}',
    ADD COLUMN engines text[] NOT NULL DEFAULT '{}',
    ADD COLUMN fga_store text,
    ADD COLUMN default_workspace_id uuid,
    ADD COLUMN deployment_token_hash text,
    ADD COLUMN release_channel text,
    ADD COLUMN deployment_version text,
    ADD COLUMN deployment_last_seen_at timestamptz,
    ADD COLUMN reported_workspace_count integer,
    ADD COLUMN reported_usage jsonb,
    ADD COLUMN updated_at timestamptz;

-- Accounts that predate phase 5 are bootstrap accounts of earlier phases:
-- their tests and consoles create workspaces freely, so their quotas do
-- not bind (a platform admin can still lower them).
UPDATE accounts SET max_workspaces = 1000000, workspace_creations_per_day = 1000000;

GRANT UPDATE ON accounts TO lake_app;
GRANT SELECT ON accounts TO lake_scheduler;

ALTER TABLE metastores
    ADD COLUMN owner text,
    ADD COLUMN owner_subject text,
    ADD COLUMN region text,
    ADD COLUMN storage_root text,
    ADD COLUMN external_access_enabled boolean NOT NULL DEFAULT true,
    ADD COLUMN created_by text,
    ADD COLUMN updated_at timestamptz;

CREATE TABLE data_planes (
    id          uuid PRIMARY KEY,
    -- NULL: the platform's managed data plane, shared by saas accounts.
    account_id  uuid REFERENCES accounts (id),
    name        text NOT NULL,
    kind        text NOT NULL CHECK (kind IN ('managed', 'customer')),
    created_at  timestamptz NOT NULL DEFAULT now(),
    created_by  text NOT NULL,
    CHECK ((kind = 'managed') = (account_id IS NULL))
);
CREATE UNIQUE INDEX data_planes_name
    ON data_planes (coalesce(account_id, '00000000-0000-0000-0000-000000000000'::uuid), name);

CREATE TABLE data_plane_agents (
    -- CN of the agent's client certificate: unique on the platform, and a
    -- revoked identity is never accepted again (the row stays).
    identity       text PRIMARY KEY,
    data_plane_id  uuid NOT NULL REFERENCES data_planes (id),
    account_id     uuid REFERENCES accounts (id),
    added_at       timestamptz NOT NULL DEFAULT now(),
    added_by       text NOT NULL,
    revoked_at     timestamptz,
    revoked_by     text
);
CREATE INDEX data_plane_agents_by_plane ON data_plane_agents (data_plane_id);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['data_planes', 'data_plane_agents']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        -- An account sees its own planes and the managed one; it writes
        -- only its own.
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id IS NULL OR account_id = lake_account()) '
            'WITH CHECK (account_id = lake_account())', t);
        EXECUTE format('CREATE POLICY scheduler ON %I TO lake_scheduler USING (true) WITH CHECK (true)', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE ON data_planes, data_plane_agents TO lake_app, lake_scheduler;

ALTER TABLE workspaces ADD COLUMN data_plane_id uuid REFERENCES data_planes (id);
CREATE INDEX workspaces_by_data_plane ON workspaces (data_plane_id);

-- The scheduler offers a job only to agents of its workspace's data plane
-- and assigns unassigned workspaces to a plane (bootstrap, first plane).
CREATE POLICY scheduler ON workspaces TO lake_scheduler USING (true) WITH CHECK (true);
GRANT SELECT ON workspaces TO lake_scheduler;
GRANT UPDATE (data_plane_id) ON workspaces TO lake_scheduler;
