-- Metastore schema, version 6: listJobs paging and the job -> workspace link.
--
-- 1. listJobs pages the calling workspace newest first by (created_at, id)
--    (contracts/openapi.yaml listJobs); this index serves that order.
-- 2. A WORKSPACE_ADMIN manages every job of its workspace through the tuple
--    `workspace:<ws> workspace job:<id>` (authz/model.fga). New jobs get it
--    through the outbox at submit time; this enqueues it for every job that
--    existed before. Re-applying a tuple is a no-op (the relay writes with
--    on_duplicate ignore), so the backfill is idempotent; one batch per
--    account, which the relay splits into OpenFGA-sized writes.
--
-- jobs and fga_outbox are under FORCE ROW LEVEL SECURITY with no tenant set
-- here, so forcing is lifted for this transaction only (the migration runs
-- as their owner) and restored before it commits.

CREATE INDEX jobs_listing ON jobs (workspace_id, created_at DESC, id DESC);

ALTER TABLE jobs NO FORCE ROW LEVEL SECURITY;
ALTER TABLE fga_outbox NO FORCE ROW LEVEL SECURITY;

INSERT INTO fga_outbox (account_id, batch_id, op, fga_user, relation, object)
SELECT j.account_id, b.batch_id, 'write', 'workspace:' || j.workspace_id, 'workspace', 'job:' || j.id
FROM jobs j
JOIN (SELECT id AS account_id, gen_random_uuid() AS batch_id FROM accounts) b USING (account_id)
ORDER BY j.account_id, j.created_at, j.id;

ALTER TABLE jobs FORCE ROW LEVEL SECURITY;
ALTER TABLE fga_outbox FORCE ROW LEVEL SECURITY;
