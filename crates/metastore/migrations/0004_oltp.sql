-- Metastore schema, version 4 (phase 3): operational Postgres (business-spec
-- oltp, ADR-014): database instances, synced tables (lake -> Postgres) and
-- change feeds (Postgres -> lake), plus their job kinds.
--
-- The control plane records names and state only; connections, Postgres
-- secrets and rows stay in the data plane (P-BOUNDARY-01). Every table is
-- workspace-scoped under FORCE ROW LEVEL SECURITY, like marts (P-TENANT-01).
-- lake_scheduler updates them when a job completes (the data plane reports
-- the snapshot copied, the LSN applied, the database created).

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export', 'sql', 'serve_copy',
                    'sync_table', 'change_feed', 'oltp_provision'));

CREATE TABLE database_instances (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    name          text NOT NULL,
    owner         text NOT NULL,
    state         text NOT NULL CHECK (state IN ('PROVISIONING', 'AVAILABLE')),
    last_job_id   uuid NOT NULL REFERENCES jobs (id),
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id, name)
);

CREATE TABLE synced_tables (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL REFERENCES accounts (id),
    workspace_id        uuid NOT NULL REFERENCES workspaces (id),
    instance_id         uuid NOT NULL REFERENCES database_instances (id),
    source_table_id     uuid NOT NULL,
    source_table        text NOT NULL,
    target_table        text NOT NULL,
    mode                text NOT NULL CHECK (mode IN ('SNAPSHOT', 'TRIGGERED')),
    snapshot_id         bigint NOT NULL,
    synced_snapshot_id  bigint,
    last_job_id         uuid NOT NULL REFERENCES jobs (id),
    created_by          text NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    synced_at           timestamptz,
    UNIQUE (instance_id, target_table)
);

-- One feed per lake table: two feeds would race for its LSN property.
CREATE TABLE change_feeds (
    id               uuid PRIMARY KEY,
    account_id       uuid NOT NULL REFERENCES accounts (id),
    workspace_id     uuid NOT NULL REFERENCES workspaces (id),
    instance_id      uuid NOT NULL REFERENCES database_instances (id),
    source_table     text NOT NULL,
    target_table_id  uuid NOT NULL UNIQUE,
    target_table     text NOT NULL,
    last_job_id      uuid NOT NULL REFERENCES jobs (id),
    applied_lsn      text,
    created_by       text NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    UNIQUE (instance_id, source_table)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['database_instances', 'synced_tables', 'change_feeds']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I '
            'USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
        EXECUTE format('CREATE POLICY scheduler ON %I TO lake_scheduler USING (true) WITH CHECK (true)', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON database_instances, synced_tables, change_feeds TO lake_app;
GRANT SELECT, UPDATE ON database_instances, synced_tables, change_feeds TO lake_scheduler;
