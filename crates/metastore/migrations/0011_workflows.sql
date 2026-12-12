-- Metastore schema, version 11 (phase 7): workflows (business-spec
-- workflows, workspace_objects workflow).
--
-- 1. workflows: the definition. Tasks, trigger, parameters and limits are
--    one JSONB document (openapi WorkflowSettings minus run_as), validated
--    by the metastore before it is written; owner and run_as are columns,
--    because authorization and the run-as rule read them.
-- 2. workflow_acl: CAN_VIEW / CAN_MANAGE_RUN / CAN_MANAGE rows, the source
--    of the workflow g_* tuples (P-SOT-02); the owner is never a row.
-- 3. workflow_schedules: the one schedule store (P-SOT-01) - the next cron
--    slot, or the snapshots a table_update trigger last saw. Only cron and
--    table_update workflows have a row.
-- 4. workflow_runs and workflow_task_runs: each run keeps the settings it
--    started with; each task run points at the job that ran it (jobs are
--    never deleted, so run history also stays in system.lakeflow.job_runs)
--    or at the child run of a run_workflow task.
--
-- Every table is workspace-scoped under FORCE ROW LEVEL SECURITY like
-- jobs. Role lake_scheduler may only read workflows, schedules and runs of
-- every tenant (to find what is due); every change is made in the tenant's
-- own transaction as lake_app.
--
-- Task compute ids are kept inside the settings document, so this version
-- does not depend on the computes table.

CREATE TABLE workflows (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    name          text NOT NULL,
    owner         text NOT NULL,
    run_as        text NOT NULL,
    settings      jsonb NOT NULL,
    paused        boolean NOT NULL DEFAULT false,
    created_at    timestamptz NOT NULL DEFAULT now(),
    created_by    text NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX workflows_listing ON workflows (workspace_id, name, id);

CREATE TABLE workflow_acl (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    workflow_id   uuid NOT NULL REFERENCES workflows (id) ON DELETE CASCADE,
    principal     text NOT NULL,
    level         text NOT NULL CHECK (level IN ('CAN_VIEW', 'CAN_MANAGE_RUN', 'CAN_MANAGE')),
    subject       text CHECK (subject IS NULL OR subject ~
        '^(user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|group:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}#member)$'),
    PRIMARY KEY (workflow_id, principal, level)
);

CREATE TABLE workflow_schedules (
    workflow_id    uuid PRIMARY KEY REFERENCES workflows (id) ON DELETE CASCADE,
    account_id     uuid NOT NULL REFERENCES accounts (id),
    workspace_id   uuid NOT NULL REFERENCES workspaces (id),
    kind           text NOT NULL CHECK (kind IN ('cron', 'table_update')),
    next_fire_at   timestamptz,
    last_fired_at  timestamptz,
    watched        jsonb NOT NULL DEFAULT '{}',
    pending_since  timestamptz
);
CREATE INDEX workflow_schedules_due ON workflow_schedules (next_fire_at) WHERE kind = 'cron';

CREATE TABLE workflow_runs (
    id               uuid PRIMARY KEY,
    account_id       uuid NOT NULL REFERENCES accounts (id),
    workspace_id     uuid NOT NULL REFERENCES workspaces (id),
    workflow_id      uuid NOT NULL REFERENCES workflows (id) ON DELETE CASCADE,
    state            text NOT NULL
                     CHECK (state IN ('queued', 'running', 'succeeded', 'failed', 'cancelled', 'skipped')),
    trigger          text NOT NULL CHECK (trigger IN ('manual', 'cron', 'table_update')),
    attempt          integer NOT NULL DEFAULT 1 CHECK (attempt >= 1),
    parameters       jsonb NOT NULL DEFAULT '{}',
    run_as           text NOT NULL,
    owner            text NOT NULL,
    settings         jsonb NOT NULL,
    parent_run_id    uuid REFERENCES workflow_runs (id) ON DELETE SET NULL,
    parent_task_key  text,
    depth            integer NOT NULL DEFAULT 0,
    created_at       timestamptz NOT NULL DEFAULT now(),
    started_at       timestamptz,
    ended_at         timestamptz
);
CREATE INDEX workflow_runs_listing ON workflow_runs (workflow_id, created_at DESC, id DESC);
CREATE INDEX workflow_runs_active ON workflow_runs (created_at) WHERE state IN ('queued', 'running');

CREATE TABLE workflow_task_runs (
    run_id        uuid NOT NULL REFERENCES workflow_runs (id) ON DELETE CASCADE,
    task_key      text NOT NULL,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    position      integer NOT NULL,
    state         text NOT NULL
                  CHECK (state IN ('queued', 'running', 'succeeded', 'failed', 'cancelled', 'skipped')),
    attempt       integer NOT NULL DEFAULT 0,
    job_id        uuid REFERENCES jobs (id),
    child_run_id  uuid REFERENCES workflow_runs (id) ON DELETE SET NULL,
    retry_at      timestamptz,
    started_at    timestamptz,
    ended_at      timestamptz,
    error         text,
    PRIMARY KEY (run_id, task_key)
);
CREATE INDEX workflow_task_runs_by_job ON workflow_task_runs (job_id) WHERE job_id IS NOT NULL;

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['workflows', 'workflow_acl', 'workflow_schedules', 'workflow_runs', 'workflow_task_runs']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
    END LOOP;
    FOREACH t IN ARRAY ARRAY['workflows', 'workflow_schedules', 'workflow_runs', 'workflow_task_runs']
    LOOP
        EXECUTE format('CREATE POLICY scheduler ON %I FOR SELECT TO lake_scheduler USING (true)', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE
    ON workflows, workflow_acl, workflow_schedules, workflow_runs, workflow_task_runs TO lake_app;
GRANT SELECT ON workflows, workflow_schedules, workflow_runs, workflow_task_runs TO lake_scheduler;
