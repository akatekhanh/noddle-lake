-- Metastore schema, version 8 (phase 4): the audit log and the system
-- tables' export state (business-spec audit, system_catalog).
--
-- 1. audit_events: one row per API call, append-only. lake_app (the request
--    path) may only SELECT and INSERT; lake_scheduler may SELECT and DELETE
--    (retention, only of events already exported); a trigger refuses UPDATE
--    for every role. Tenant rows under FORCE ROW LEVEL SECURITY by account;
--    workspace filtering is done in queries, because the account-level
--    listing reads every workspace. seq is the export cursor.
-- 2. jobs.change_seq / jobs.updated_at: set by a trigger from a sequence on
--    INSERT and on every UPDATE that changes a column of
--    system.lakeflow.job_runs (lease renewals do not), so the export finds
--    the jobs that changed since its cursor. Existing rows are backfilled.
-- 3. Job kind system_export, at most one open (pending or running) per
--    account and system table.
-- 4. system_exports: each system table's export cursor per account,
--    written by lake_scheduler when an export job completes.
--
-- jobs is under FORCE ROW LEVEL SECURITY with no tenant set here, so
-- forcing is lifted for the backfill only (the migration runs as its
-- owner) and restored before this transaction commits.

CREATE TABLE audit_events (
    seq             bigserial NOT NULL UNIQUE,
    event_id        uuid PRIMARY KEY,
    account_id      uuid NOT NULL REFERENCES accounts (id),
    workspace_id    uuid,
    principal       text,
    internal        boolean NOT NULL DEFAULT false,
    job_id          uuid,
    source_address  text,
    user_agent      text,
    service         text NOT NULL,
    action          text NOT NULL,
    method          text NOT NULL,
    path            text NOT NULL,
    status_code     integer NOT NULL,
    error_code      text,
    request_params  jsonb,
    event_time      timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX audit_events_listing ON audit_events (account_id, event_time DESC, event_id DESC);
CREATE INDEX audit_events_by_workspace ON audit_events (account_id, workspace_id, event_time DESC, event_id DESC);
CREATE INDEX audit_events_by_principal ON audit_events (account_id, principal, event_time DESC, event_id DESC);
CREATE INDEX audit_events_by_action ON audit_events (account_id, action, event_time DESC, event_id DESC);
CREATE INDEX audit_events_export ON audit_events (account_id, seq);

ALTER TABLE audit_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_events FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON audit_events
    USING (account_id = lake_account())
    WITH CHECK (account_id = lake_account());
CREATE POLICY scheduler ON audit_events TO lake_scheduler USING (true);

CREATE FUNCTION audit_events_append_only() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    RAISE EXCEPTION 'audit events are append-only'
        USING ERRCODE = 'insufficient_privilege';
END
$$;

CREATE TRIGGER audit_events_no_update
    BEFORE UPDATE ON audit_events
    FOR EACH STATEMENT EXECUTE FUNCTION audit_events_append_only();

GRANT SELECT, INSERT ON audit_events TO lake_app;
GRANT USAGE ON SEQUENCE audit_events_seq_seq TO lake_app;
GRANT SELECT, DELETE ON audit_events TO lake_scheduler;

-- 2. Job change cursor.
CREATE SEQUENCE jobs_change_seq AS bigint;
ALTER TABLE jobs ADD COLUMN change_seq bigint;
ALTER TABLE jobs ADD COLUMN updated_at timestamptz;

ALTER TABLE jobs NO FORCE ROW LEVEL SECURITY;
UPDATE jobs j
SET change_seq = o.seq,
    updated_at = coalesce(j.finished_at, j.created_at)
FROM (
    SELECT id, nextval('jobs_change_seq') AS seq
    FROM (SELECT id FROM jobs ORDER BY created_at, id) ordered
) o
WHERE j.id = o.id;
ALTER TABLE jobs FORCE ROW LEVEL SECURITY;

CREATE FUNCTION jobs_touch() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF (NEW.kind, NEW.workspace_id, NEW.status, NEW.owner, NEW.run_as, NEW.attempt,
            NEW.max_attempts, NEW.error, NEW.finished_at)
           IS NOT DISTINCT FROM
           (OLD.kind, OLD.workspace_id, OLD.status, OLD.owner, OLD.run_as, OLD.attempt,
            OLD.max_attempts, OLD.error, OLD.finished_at) THEN
            NEW.change_seq := OLD.change_seq;
            NEW.updated_at := OLD.updated_at;
            RETURN NEW;
        END IF;
    END IF;
    NEW.change_seq := nextval('jobs_change_seq');
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END
$$;

CREATE TRIGGER jobs_touch
    BEFORE INSERT OR UPDATE ON jobs
    FOR EACH ROW EXECUTE FUNCTION jobs_touch();

ALTER TABLE jobs ALTER COLUMN change_seq SET NOT NULL;
ALTER TABLE jobs ALTER COLUMN updated_at SET NOT NULL;
CREATE INDEX jobs_by_change_seq ON jobs (account_id, change_seq);

GRANT USAGE ON SEQUENCE jobs_change_seq TO lake_app, lake_scheduler;

-- 3. system_export jobs.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export', 'sql', 'serve_copy',
                    'sync_table', 'change_feed', 'oltp_provision', 'system_export'));

CREATE UNIQUE INDEX jobs_one_open_system_export
    ON jobs (account_id, (payload->>'system_table'))
    WHERE kind = 'system_export' AND status IN ('pending', 'running');
CREATE INDEX jobs_system_exports
    ON jobs (account_id, (payload->>'system_table'), created_at DESC, id DESC)
    WHERE kind = 'system_export';

-- 4. Export cursors.
CREATE TABLE system_exports (
    account_id        uuid NOT NULL REFERENCES accounts (id),
    table_name        text NOT NULL,
    export_cursor     bigint NOT NULL DEFAULT 0,
    last_exported_at  timestamptz,
    PRIMARY KEY (account_id, table_name)
);

ALTER TABLE system_exports ENABLE ROW LEVEL SECURITY;
ALTER TABLE system_exports FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON system_exports
    USING (account_id = lake_account())
    WITH CHECK (account_id = lake_account());
CREATE POLICY scheduler ON system_exports TO lake_scheduler USING (true) WITH CHECK (true);

GRANT SELECT ON system_exports TO lake_app;
GRANT SELECT, INSERT, UPDATE ON system_exports TO lake_scheduler;
-- The scheduler runs the export per account.
GRANT SELECT ON accounts TO lake_scheduler;
