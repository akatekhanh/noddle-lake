-- Metastore schema, version 10 (phase 6, ADR-027): compute.
--
-- 1. computes: job pools and SQL warehouses of a workspace (business-spec
--    compute), one engine and kind each, managed or attached, classic or
--    serverless. An attached compute has a compute principal
--    (compute-<id>) and a client id; only the SHA-256 of its secret is
--    stored. Every workspace gets one default compute (is_default), created
--    by the metastore on first use, so no backfill runs here.
-- 2. compute_acl: CAN_USE, CAN_MONITOR and CAN_MANAGE grants with the
--    tuple subject they were written with (as job_acl since 0007). The
--    owner is computes.owner; the tuples reach OpenFGA through fga_outbox.
-- 3. compute_events (state timeline) and compute_samples (running and
--    queued jobs per minute) back getComputeHealth.
-- 4. jobs.compute_id: the compute a job runs on. Jobs queued before this
--    version keep NULL and run as before, without a compute's limits.
--
-- The scheduler role reads every tenant's computes (auto-start, auto-stop,
-- claim admission under a row lock, attached-engine sign-in) like it reads
-- jobs; the request path stays tenant-scoped under FORCE ROW LEVEL SECURITY.

CREATE TABLE computes (
    id                uuid PRIMARY KEY,
    account_id        uuid NOT NULL REFERENCES accounts (id),
    workspace_id      uuid NOT NULL REFERENCES workspaces (id),
    name              text NOT NULL,
    engine            text NOT NULL CHECK (engine IN ('duckdb', 'spark', 'trino')),
    kind              text NOT NULL CHECK (kind IN ('job_pool', 'sql_warehouse')),
    run_mode          text NOT NULL CHECK (run_mode IN ('managed', 'attached')),
    placement         text NOT NULL CHECK (placement IN ('classic', 'serverless')),
    size              text CHECK (size IN ('2X-Small', 'X-Small', 'Small', 'Medium', 'Large')),
    max_workers       integer NOT NULL CHECK (max_workers >= 1),
    auto_stop_minutes integer NOT NULL CHECK (auto_stop_minutes >= 0),
    state             text NOT NULL DEFAULT 'stopped'
        CHECK (state IN ('stopped', 'starting', 'running', 'stopping', 'error')),
    state_message     text,
    state_changed_at  timestamptz NOT NULL,
    is_default        boolean NOT NULL DEFAULT false,
    principal         text UNIQUE,
    client_id         uuid UNIQUE,
    secret_hash       text,
    owner             text NOT NULL,
    created_at        timestamptz NOT NULL,
    created_by        text NOT NULL,
    last_heartbeat_at timestamptz,
    UNIQUE (workspace_id, name),
    CONSTRAINT computes_attached_principal
        CHECK ((run_mode = 'attached') = (principal IS NOT NULL AND client_id IS NOT NULL)),
    CONSTRAINT computes_managed_size CHECK ((run_mode = 'managed') = (size IS NOT NULL)),
    CONSTRAINT computes_serverless_duckdb
        CHECK (placement = 'classic' OR (engine = 'duckdb' AND run_mode = 'managed'))
);
CREATE UNIQUE INDEX computes_one_default ON computes (workspace_id) WHERE is_default;
CREATE INDEX computes_active ON computes (state) WHERE state <> 'stopped';

CREATE TABLE compute_acl (
    account_id   uuid NOT NULL REFERENCES accounts (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    compute_id   uuid NOT NULL REFERENCES computes (id) ON DELETE CASCADE,
    principal    text NOT NULL,
    level        text NOT NULL CHECK (level IN ('CAN_USE', 'CAN_MONITOR', 'CAN_MANAGE')),
    subject      text CONSTRAINT compute_acl_subject_format CHECK (subject IS NULL OR subject ~
        '^(user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'
        '|group:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}#member)$'),
    PRIMARY KEY (compute_id, principal, level)
);

CREATE TABLE compute_events (
    id           bigserial PRIMARY KEY,
    account_id   uuid NOT NULL REFERENCES accounts (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    compute_id   uuid NOT NULL REFERENCES computes (id) ON DELETE CASCADE,
    at           timestamptz NOT NULL,
    state        text NOT NULL,
    message      text
);
CREATE INDEX compute_events_by_compute ON compute_events (compute_id, at);

CREATE TABLE compute_samples (
    account_id   uuid NOT NULL REFERENCES accounts (id),
    workspace_id uuid NOT NULL REFERENCES workspaces (id),
    compute_id   uuid NOT NULL REFERENCES computes (id) ON DELETE CASCADE,
    at           timestamptz NOT NULL,
    running      integer NOT NULL,
    queued       integer NOT NULL,
    PRIMARY KEY (compute_id, at)
);

ALTER TABLE jobs ADD COLUMN compute_id uuid REFERENCES computes (id) ON DELETE SET NULL;
CREATE INDEX jobs_by_compute ON jobs (compute_id, status, created_at) WHERE compute_id IS NOT NULL;

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['computes', 'compute_acl', 'compute_events', 'compute_samples']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['computes', 'compute_events', 'compute_samples']
    LOOP
        EXECUTE format('CREATE POLICY scheduler ON %I TO lake_scheduler USING (true) WITH CHECK (true)', t);
    END LOOP;
END $$;

GRANT SELECT, INSERT, UPDATE, DELETE ON computes, compute_acl TO lake_app;
GRANT SELECT, INSERT ON compute_events, compute_samples TO lake_app;
GRANT USAGE ON SEQUENCE compute_events_id_seq TO lake_app, lake_scheduler;
GRANT SELECT, UPDATE ON computes TO lake_scheduler;
GRANT SELECT, INSERT ON compute_events, compute_samples TO lake_scheduler;
