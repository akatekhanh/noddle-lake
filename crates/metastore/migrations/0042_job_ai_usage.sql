-- Metastore schema, version 42 (phase 14, P14c): AI function counts of a
-- sql job - batch inference in jobs (business-spec ai.ai_functions,
-- AC-AI14-05; openapi Job.ai_usage).
--
-- The agent reports a job's counts while it runs (agent.proto
-- JobProgress.ai) and at completion; the scheduler keeps the latest of the
-- current attempt here. Counts only (M1): rows, failed_rows, calls and
-- tokens - never a prompt, an answer or a row value, which stay in the
-- data plane (M2). NULL for a job that called no AI function. The
-- existing table grants (lake_app, lake_scheduler) cover the column.

ALTER TABLE jobs ADD COLUMN ai_usage jsonb
    CHECK (ai_usage IS NULL OR jsonb_typeof(ai_usage) = 'object');
