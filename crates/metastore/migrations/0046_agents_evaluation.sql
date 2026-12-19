-- Metastore schema, version 46 (phase 17, P17a): agents, evaluation datasets
-- and runs (business-spec ai.agents, ai.evaluation).
--
-- 1. uc_model_versions.kind and .agent: a model version registered as an
--    agent (createAgentVersion) holds its definition - system prompt, chat
--    endpoint, tools, max steps - as one JSONB document checked by
--    lake-catalog before it is written (M1). Versions are immutable.
-- 2. evaluation_datasets: lake tables registered as evaluation datasets, by
--    table id (the name is read back from the catalog). Rows stay in the
--    data plane.
-- 3. evaluation_runs: a run's definition - dataset, candidate and judge
--    endpoints, scorers, label, row cap, result table name - and its job;
--    state and per-scorer counts are read from the job (jobs.result, M1
--    counts). Judge prompts, answers and rationales stay in the data plane.
--    The scheduler reads a run when its job is claimed (the spec is rebuilt
--    from this record, never from the job's payload).
-- 4. Job kind evaluation (queued by createEvaluationRun only).

ALTER TABLE uc_model_versions
    ADD COLUMN kind text NOT NULL DEFAULT 'model' CHECK (kind IN ('model', 'agent')),
    ADD COLUMN agent jsonb CHECK (agent IS NULL OR jsonb_typeof(agent) = 'object'),
    ADD CONSTRAINT uc_model_versions_agent_kind CHECK ((kind = 'agent') = (agent IS NOT NULL));

CREATE TABLE evaluation_datasets (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    table_id      uuid NOT NULL,
    columns       text[] NOT NULL DEFAULT '{}',
    created_at    timestamptz NOT NULL DEFAULT now(),
    created_by    text NOT NULL,
    UNIQUE (workspace_id, table_id)
);

CREATE TABLE evaluation_runs (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL REFERENCES accounts (id),
    workspace_id        uuid NOT NULL REFERENCES workspaces (id),
    dataset_id          uuid NOT NULL REFERENCES evaluation_datasets (id) ON DELETE CASCADE,
    dataset_table_id    uuid NOT NULL,
    candidate_endpoint  text NOT NULL,
    candidate_entity    text,
    judge_endpoint      text,
    scorers             jsonb NOT NULL CHECK (jsonb_typeof(scorers) = 'array'),
    label               text,
    max_rows            integer NOT NULL CHECK (max_rows BETWEEN 1 AND 5000),
    results_table       text NOT NULL,
    job_id              uuid NOT NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    created_by          text NOT NULL
);
CREATE INDEX evaluation_runs_listing ON evaluation_runs (workspace_id, dataset_id, created_at DESC);
CREATE UNIQUE INDEX evaluation_runs_job ON evaluation_runs (job_id);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['evaluation_datasets', 'evaluation_runs']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
    END LOOP;
END
$$;
CREATE POLICY scheduler ON evaluation_runs TO lake_scheduler USING (true);

GRANT SELECT, INSERT, UPDATE, DELETE ON evaluation_datasets, evaluation_runs TO lake_app;
GRANT SELECT ON evaluation_runs TO lake_scheduler;

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export', 'sql', 'serve_copy',
                    'sync_table', 'change_feed', 'oltp_provision', 'system_export', 'vector_sync',
                    'stream_ingest', 'workspace_purge', 'evaluation'));

-- Tables with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
