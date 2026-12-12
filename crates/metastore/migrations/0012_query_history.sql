-- Metastore schema, version 12 (phase 8): query history (business-spec
-- insights.query_history) and daily use of database instances (business-spec
-- oltp: stop and start, capacity, backups).
--
-- query_history keeps the M1 part of each statement only: who, which compute,
-- the statement's kind, the tables read, timings, rows, bytes, status and an
-- error class. Statement text, rows, error messages and profiles stay in the
-- data plane (P-BOUNDARY-01). The query gateway reports entries; the rows
-- are workspace-scoped under FORCE ROW LEVEL SECURITY (P-TENANT-01).
--
-- Stop, start and backup jobs keep the oltp_provision job kind (their
-- payload names the action), so jobs_kind_check is unchanged.

CREATE TABLE query_history (
    account_id      uuid NOT NULL REFERENCES accounts (id),
    workspace_id    uuid NOT NULL,
    statement_id    uuid NOT NULL,
    principal       text NOT NULL,
    compute_id      uuid NOT NULL,
    compute_name    text NOT NULL DEFAULT '',
    source          text NOT NULL
                    CHECK (source IN ('sql_editor', 'job', 'workflow', 'dashboard', 'api')),
    statement_kind  text NOT NULL,
    tables          text[] NOT NULL DEFAULT '{}',
    status          text NOT NULL CHECK (status IN ('running', 'succeeded', 'failed', 'cancelled')),
    error_class     text,
    started_at      bigint NOT NULL,
    duration_ms     bigint,
    rows            bigint,
    bytes_read      bigint,
    PRIMARY KEY (workspace_id, statement_id)
);
CREATE INDEX query_history_newest ON query_history (workspace_id, started_at DESC, statement_id DESC);
CREATE INDEX query_history_compute ON query_history (workspace_id, compute_id, started_at DESC);

ALTER TABLE database_instances DROP CONSTRAINT database_instances_state_check;
ALTER TABLE database_instances ADD CONSTRAINT database_instances_state_check
    CHECK (state IN ('PROVISIONING', 'AVAILABLE', 'STOPPING', 'STOPPED', 'STARTING'));
ALTER TABLE database_instances
    ADD COLUMN capacity text NOT NULL DEFAULT 'CU_1'
        CHECK (capacity IN ('CU_1', 'CU_2', 'CU_4', 'CU_8')),
    ADD COLUMN backup_retention_days integer NOT NULL DEFAULT 7
        CHECK (backup_retention_days BETWEEN 1 AND 35);

-- One row per backup; its job takes the dump (the backup id is the job id),
-- so its state and size are the job's status and result.
CREATE TABLE database_backups (
    id            uuid PRIMARY KEY REFERENCES jobs (id),
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL,
    instance_id   uuid NOT NULL REFERENCES database_instances (id) ON DELETE CASCADE,
    kind          text NOT NULL CHECK (kind IN ('scheduled', 'manual')),
    created_at    timestamptz NOT NULL DEFAULT now(),
    expires_at    timestamptz
);
CREATE INDEX database_backups_newest ON database_backups (instance_id, created_at DESC);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['query_history', 'database_backups']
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

GRANT SELECT, INSERT, UPDATE ON query_history TO lake_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON database_backups TO lake_app;
-- The scheduler finds instances due a scheduled backup across tenants.
GRANT SELECT ON database_backups TO lake_scheduler;
