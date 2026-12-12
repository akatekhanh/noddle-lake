-- Metastore schema, version 20 (phase 8 and 9 follow-ups).
--
-- 1. query.history export cursor (business-spec system_catalog): the
--    control plane keeps the M1 part of each statement; its seq is the cue
--    for the data plane to write the statement's full record (text
--    included, M2) from its own statement log into system.query.history.
--    seq and changed_at are set by a trigger on INSERT and on every UPDATE
--    (a running entry becomes finished), so the export finds what changed.
-- 2. Compute idle (business-spec compute.rules): the scheduler reads
--    query_history, so gateway statements count as compute activity.
-- 3. Expired backups (business-spec oltp, backup_retention_days): each
--    expired backup gets a deletion job; its record goes once the data
--    plane has deleted the dump.

-- 1. and 2.
CREATE SEQUENCE query_history_seq AS bigint;
ALTER TABLE query_history ADD COLUMN seq bigint;
ALTER TABLE query_history ADD COLUMN changed_at timestamptz;

ALTER TABLE query_history NO FORCE ROW LEVEL SECURITY;
UPDATE query_history q
SET seq = o.seq,
    changed_at = now()
FROM (
    SELECT workspace_id, statement_id, nextval('query_history_seq') AS seq
    FROM (SELECT workspace_id, statement_id FROM query_history
          ORDER BY started_at, statement_id) ordered
) o
WHERE q.workspace_id = o.workspace_id AND q.statement_id = o.statement_id;
ALTER TABLE query_history FORCE ROW LEVEL SECURITY;

CREATE FUNCTION query_history_touch() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    NEW.seq := nextval('query_history_seq');
    NEW.changed_at := clock_timestamp();
    RETURN NEW;
END
$$;

CREATE TRIGGER query_history_touch
    BEFORE INSERT OR UPDATE ON query_history
    FOR EACH ROW EXECUTE FUNCTION query_history_touch();

ALTER TABLE query_history ALTER COLUMN seq SET NOT NULL;
ALTER TABLE query_history ALTER COLUMN changed_at SET NOT NULL;
CREATE INDEX query_history_by_seq ON query_history (account_id, seq);

GRANT USAGE ON SEQUENCE query_history_seq TO lake_app, lake_scheduler;
-- The scheduler policy exists since version 12; the grant was missing.
GRANT SELECT ON query_history TO lake_scheduler;

-- 3.
ALTER TABLE database_backups ADD COLUMN delete_job_id uuid REFERENCES jobs (id);
CREATE INDEX database_backups_expiring ON database_backups (expires_at)
    WHERE expires_at IS NOT NULL;
