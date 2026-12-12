-- Metastore schema, version 22: every job a workflow task run produced.
--
-- workflow_task_runs keeps one row per (run, task) and points at the job
-- that ran it last, so a repair overwrote the link of the job it replaced
-- and system.lakeflow.job_runs lost that job's workflow_id and
-- workflow_run_id. workflow_task_jobs is append-only: one row per job a
-- task run ever pointed at (the original and every repair), written by a
-- trigger in the transaction that sets workflow_task_runs.job_id, so no
-- write path can miss it. Rows are never updated; they go with their run
-- (ON DELETE CASCADE, like the task runs).
--
-- Workspace-scoped under FORCE ROW LEVEL SECURITY like workflow_task_runs;
-- lake_scheduler reads every tenant's rows (system export, run_of_job).
-- The backfill copies today's links; workflow_task_runs is forced and no
-- tenant is set here, so forcing is lifted for this transaction only (the
-- migration runs as the tables' owner) and restored before it commits.

CREATE TABLE workflow_task_jobs (
    job_id        uuid PRIMARY KEY REFERENCES jobs (id),
    run_id        uuid NOT NULL REFERENCES workflow_runs (id) ON DELETE CASCADE,
    task_key      text NOT NULL,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX workflow_task_jobs_by_task ON workflow_task_jobs (run_id, task_key);

ALTER TABLE workflow_task_jobs ENABLE ROW LEVEL SECURITY;
ALTER TABLE workflow_task_jobs FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workflow_task_jobs
    USING (account_id = lake_account() AND workspace_id = lake_workspace())
    WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace());
CREATE POLICY scheduler ON workflow_task_jobs FOR SELECT TO lake_scheduler USING (true);

GRANT SELECT, INSERT ON workflow_task_jobs TO lake_app;
GRANT SELECT ON workflow_task_jobs TO lake_scheduler;

CREATE FUNCTION workflow_task_job_linked() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    INSERT INTO workflow_task_jobs (job_id, run_id, task_key, account_id, workspace_id)
    VALUES (NEW.job_id, NEW.run_id, NEW.task_key, NEW.account_id, NEW.workspace_id)
    ON CONFLICT (job_id) DO NOTHING;
    RETURN NEW;
END
$$;

CREATE TRIGGER workflow_task_job_inserted
    AFTER INSERT ON workflow_task_runs
    FOR EACH ROW WHEN (NEW.job_id IS NOT NULL)
    EXECUTE FUNCTION workflow_task_job_linked();

CREATE TRIGGER workflow_task_job_changed
    AFTER UPDATE OF job_id ON workflow_task_runs
    FOR EACH ROW WHEN (NEW.job_id IS NOT NULL AND NEW.job_id IS DISTINCT FROM OLD.job_id)
    EXECUTE FUNCTION workflow_task_job_linked();

ALTER TABLE workflow_task_runs NO FORCE ROW LEVEL SECURITY;
ALTER TABLE workflow_task_jobs NO FORCE ROW LEVEL SECURITY;

INSERT INTO workflow_task_jobs (job_id, run_id, task_key, account_id, workspace_id)
SELECT job_id, run_id, task_key, account_id, workspace_id
FROM workflow_task_runs
WHERE job_id IS NOT NULL
ON CONFLICT (job_id) DO NOTHING;

ALTER TABLE workflow_task_runs FORCE ROW LEVEL SECURITY;
ALTER TABLE workflow_task_jobs FORCE ROW LEVEL SECURITY;
