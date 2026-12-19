-- Metastore schema, version 44 (phase 17, P17b): quality monitors
-- (business-spec quality_monitors).
--
-- 1. quality_monitors: one row per monitored table, removed with its table
--    entry - the definition as given (openapi QualityMonitorDefinition, M1),
--    the owner refresh jobs run as, the workspace whose data plane runs
--    them, the two metric tables (ids; a dropped one becomes NULL) and the
--    next cron slot. Account-scoped like the tables they describe.
-- 2. quality_monitor_refreshes: one row per refresh - its trigger, the job
--    ids of its profile and drift jobs and the state the scheduler settles
--    from them. At most one pending or running refresh per monitor (unique
--    index). Counts and states only; metric rows live in the data plane.
--
-- The scheduler role reads both across tenants (due monitors, active
-- refreshes) and changes nothing; each item is handled in its tenant's own
-- transaction as lake_app.

CREATE TABLE quality_monitors (
    table_id          uuid PRIMARY KEY REFERENCES tables (id) ON DELETE CASCADE,
    account_id        uuid NOT NULL REFERENCES accounts (id),
    workspace_id      uuid NOT NULL REFERENCES workspaces (id),
    owner             text NOT NULL,
    definition        jsonb NOT NULL CHECK (jsonb_typeof(definition) = 'object'),
    output_schema_id  uuid NOT NULL,
    profile_table_id  uuid REFERENCES tables (id) ON DELETE SET NULL,
    drift_table_id    uuid REFERENCES tables (id) ON DELETE SET NULL,
    next_refresh_at   timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    created_by        text NOT NULL,
    updated_at        timestamptz,
    updated_by        text
);
CREATE INDEX quality_monitors_due ON quality_monitors (next_refresh_at)
    WHERE next_refresh_at IS NOT NULL;

CREATE TABLE quality_monitor_refreshes (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    table_id      uuid NOT NULL REFERENCES quality_monitors (table_id) ON DELETE CASCADE,
    trigger       text NOT NULL CHECK (trigger IN ('manual', 'schedule')),
    state         text NOT NULL CHECK (state IN ('pending', 'running', 'succeeded', 'failed', 'cancelled')),
    profile_job   uuid NOT NULL,
    drift_job     uuid,
    error         text CHECK (error IS NULL OR length(error) <= 4096),
    created_at    timestamptz NOT NULL DEFAULT now(),
    created_by    text NOT NULL,
    finished_at   timestamptz
);
CREATE INDEX quality_monitor_refreshes_history
    ON quality_monitor_refreshes (table_id, created_at DESC);
CREATE UNIQUE INDEX quality_monitor_refreshes_one_active
    ON quality_monitor_refreshes (table_id) WHERE state IN ('pending', 'running');

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['quality_monitors', 'quality_monitor_refreshes']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account()) '
            'WITH CHECK (account_id = lake_account())', t);
        EXECUTE format('CREATE POLICY scheduler ON %I FOR SELECT TO lake_scheduler USING (true)', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON quality_monitors, quality_monitor_refreshes TO lake_app;
GRANT SELECT ON quality_monitors, quality_monitor_refreshes TO lake_scheduler;

-- Tables with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
