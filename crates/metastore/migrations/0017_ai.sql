-- Metastore schema, version 17 (phase 10): the AI platform (business-spec
-- ai, ADR-026).
--
-- 1. serving_endpoints: workspace objects serving external models through
--    OPENAI_COMPATIBLE connections. config is the openapi
--    ServingEndpointConfig (names of connections and served entities, never
--    a key: keys stay in the data plane). creator is recorded once; the
--    creator's USE CONNECTION / EXECUTE is checked at create and update.
-- 2. serving_endpoint_acl / vector_search_endpoint_acl: granted levels with
--    the tuple subject they were written with (as compute_acl); the owner
--    is the creator, its tuple goes through fga_outbox.
-- 3. serving_endpoint_usage: one row per gateway call (M1 counts and
--    latency, never a payload), idempotent on (endpoint, request id).
-- 4. vector_search_endpoints and vector_indexes: an index is a catalog
--    table (table_id) built from a source table by vector_sync jobs.
-- 5. feature_tables: catalog tables marked with primary and timestamp keys
--    (account-scoped, like the tables they mark).
-- 6. Job kind vector_sync.
--
-- Workspace tables are tenant-scoped under FORCE ROW LEVEL SECURITY
-- (P-TENANT-01); the scheduler role updates vector_indexes when a sync
-- completes, pinned to the job's workspace.

CREATE TABLE serving_endpoints (
    id           uuid PRIMARY KEY,
    account_id   uuid NOT NULL REFERENCES accounts (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    name         text NOT NULL,
    state        text NOT NULL CHECK (state IN ('NOT_READY', 'READY', 'UPDATE_FAILED', 'STOPPED')),
    config       jsonb NOT NULL,
    creator      text NOT NULL,
    created_at   timestamptz NOT NULL,
    updated_at   timestamptz NOT NULL,
    UNIQUE (workspace_id, name)
);

CREATE TABLE serving_endpoint_acl (
    account_id   uuid NOT NULL REFERENCES accounts (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    endpoint_id  uuid NOT NULL REFERENCES serving_endpoints (id) ON DELETE CASCADE,
    principal    text NOT NULL,
    level        text NOT NULL CHECK (level IN ('CAN_VIEW', 'CAN_QUERY', 'CAN_MANAGE')),
    subject      text CONSTRAINT serving_endpoint_acl_subject_format CHECK (subject IS NULL OR subject ~
        '^(user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'
        '|group:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}#member)$'),
    PRIMARY KEY (endpoint_id, principal, level)
);

CREATE TABLE serving_endpoint_usage (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    endpoint_id   uuid NOT NULL REFERENCES serving_endpoints (id) ON DELETE CASCADE,
    request_id    uuid NOT NULL,
    principal     text NOT NULL,
    served_entity text,
    at            timestamptz NOT NULL,
    input_tokens  bigint NOT NULL CHECK (input_tokens >= 0),
    output_tokens bigint NOT NULL CHECK (output_tokens >= 0),
    latency_ms    bigint NOT NULL CHECK (latency_ms >= 0),
    status        text NOT NULL,
    PRIMARY KEY (endpoint_id, request_id)
);
CREATE INDEX serving_endpoint_usage_by_time ON serving_endpoint_usage (endpoint_id, at);

CREATE TABLE vector_search_endpoints (
    id           uuid PRIMARY KEY,
    account_id   uuid NOT NULL REFERENCES accounts (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    name         text NOT NULL,
    creator      text NOT NULL,
    created_at   timestamptz NOT NULL,
    UNIQUE (workspace_id, name)
);

CREATE TABLE vector_search_endpoint_acl (
    account_id   uuid NOT NULL REFERENCES accounts (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    endpoint_id  uuid NOT NULL REFERENCES vector_search_endpoints (id) ON DELETE CASCADE,
    principal    text NOT NULL,
    level        text NOT NULL CHECK (level IN ('CAN_USE', 'CAN_MANAGE')),
    subject      text CONSTRAINT vector_search_endpoint_acl_subject_format CHECK (subject IS NULL OR subject ~
        '^(user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'
        '|group:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}#member)$'),
    PRIMARY KEY (endpoint_id, principal, level)
);

CREATE TABLE vector_indexes (
    id                   uuid PRIMARY KEY,
    account_id           uuid NOT NULL REFERENCES accounts (id),
    workspace_id         uuid NOT NULL REFERENCES workspaces (id),
    endpoint_id          uuid NOT NULL REFERENCES vector_search_endpoints (id),
    name                 text NOT NULL,
    table_id             uuid NOT NULL UNIQUE REFERENCES tables (id) ON DELETE CASCADE,
    source_table         text NOT NULL,
    source_table_id      uuid NOT NULL,
    primary_key          text NOT NULL,
    source_column        text NOT NULL,
    embedding_endpoint   text,
    embedding_dimension  integer CHECK (embedding_dimension BETWEEN 1 AND 8192),
    sync_mode            text NOT NULL CHECK (sync_mode IN ('triggered', 'continuous')),
    creator              text NOT NULL,
    status               text NOT NULL CHECK (status IN ('PROVISIONING', 'ONLINE', 'SYNCING', 'FAILED')),
    indexed_rows         bigint NOT NULL DEFAULT 0,
    last_synced_snapshot bigint,
    last_job_id          uuid,
    synced_at            timestamptz,
    created_at           timestamptz NOT NULL,
    UNIQUE (workspace_id, name),
    CONSTRAINT vector_indexes_one_embedding
        CHECK ((embedding_endpoint IS NULL) <> (embedding_dimension IS NULL))
);
CREATE INDEX vector_indexes_by_endpoint ON vector_indexes (endpoint_id);

CREATE TABLE feature_tables (
    table_id      uuid PRIMARY KEY REFERENCES tables (id) ON DELETE CASCADE,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    full_name     text NOT NULL,
    primary_keys  text[] NOT NULL CHECK (cardinality(primary_keys) BETWEEN 1 AND 8),
    timestamp_key text,
    owner         text NOT NULL,
    comment       text,
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX feature_tables_by_name ON feature_tables (account_id, full_name);

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export', 'sql', 'serve_copy',
                    'sync_table', 'change_feed', 'oltp_provision', 'system_export', 'vector_sync'));

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['serving_endpoints', 'serving_endpoint_acl', 'serving_endpoint_usage',
                             'vector_search_endpoints', 'vector_search_endpoint_acl', 'vector_indexes']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
    END LOOP;
END $$;
CREATE POLICY scheduler ON vector_indexes TO lake_scheduler USING (true) WITH CHECK (true);

ALTER TABLE feature_tables ENABLE ROW LEVEL SECURITY;
ALTER TABLE feature_tables FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON feature_tables USING (account_id = lake_account())
    WITH CHECK (account_id = lake_account());

GRANT SELECT, INSERT, UPDATE, DELETE ON serving_endpoints, serving_endpoint_acl,
    vector_search_endpoints, vector_search_endpoint_acl, vector_indexes, feature_tables TO lake_app;
GRANT SELECT, INSERT ON serving_endpoint_usage TO lake_app;
GRANT SELECT, UPDATE ON vector_indexes TO lake_scheduler;
