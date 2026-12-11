-- Metastore schema, version 7: hardening from the security review of
-- 2026-12-11 (findings 1, 4 and 5).
--
-- 1. oltp_cleanups: what a cleanup job drops (a deleted synced table,
--    change feed or database instance), recorded by the service that
--    deletes the record, in the same transaction as the job. The scheduler
--    rebuilds a drop's agent spec from this row and never from the job
--    payload: database = db_<instance_id>, slot and publication =
--    noddle_feed_<record_id>, pg_table = the synced table's target or the
--    feed's source.
-- 2. fga_outbox dead letters: a batch OpenFGA refuses as invalid
--    (validation_error) leaves the queue instead of blocking every later
--    batch of the account. dead_at / dead_reason mark it; applied_at is set
--    as well and means "left the queue", so a relay built before this
--    version skips the batch too.
-- 3. Tuple subjects: grant, ACL and member rows and the catalog owner store
--    the subject their tuple was written with (user:<id> or
--    group:<id>#member), so a revoke or an ownership transfer deletes
--    exactly that tuple even after a group with the same name appears.
--    NULL only on rows written before this version: the metastore backfills
--    them at startup, because a user's subject is a UUIDv5 of the name that
--    the database cannot compute.
--
-- DDL only: no row is read or written, so row-level security stays forced
-- throughout. Every statement is idempotent.

CREATE TABLE IF NOT EXISTS oltp_cleanups (
    job_id        uuid PRIMARY KEY REFERENCES jobs (id) ON DELETE CASCADE,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    kind          text NOT NULL CHECK (kind IN ('sync_table', 'change_feed', 'oltp_provision')),
    record_id     uuid NOT NULL,
    instance_id   uuid NOT NULL,
    pg_table      text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT oltp_cleanups_pg_table CHECK ((kind = 'oltp_provision') = (pg_table IS NULL))
);

ALTER TABLE oltp_cleanups ENABLE ROW LEVEL SECURITY;
ALTER TABLE oltp_cleanups FORCE ROW LEVEL SECURITY;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_policies WHERE tablename = 'oltp_cleanups' AND policyname = 'tenant'
    ) THEN
        CREATE POLICY tenant ON oltp_cleanups
            USING (account_id = lake_account() AND workspace_id = lake_workspace())
            WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace());
    END IF;
END
$$;

GRANT SELECT, INSERT ON oltp_cleanups TO lake_app;

ALTER TABLE fga_outbox ADD COLUMN IF NOT EXISTS dead_at timestamptz;
ALTER TABLE fga_outbox ADD COLUMN IF NOT EXISTS dead_reason text;
CREATE INDEX IF NOT EXISTS fga_outbox_dead ON fga_outbox (account_id, id) WHERE dead_at IS NOT NULL;

DO $$
DECLARE
    pattern constant text :=
        '^(user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'
        '|group:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}#member)$';
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['grants', 'job_acl', 'database_instance_acl', 'workspace_members']
    LOOP
        EXECUTE format('ALTER TABLE %I ADD COLUMN IF NOT EXISTS subject text', t);
        IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = t || '_subject_format') THEN
            EXECUTE format('ALTER TABLE %I ADD CONSTRAINT %I CHECK (subject IS NULL OR subject ~ %L)',
                           t, t || '_subject_format', pattern);
        END IF;
    END LOOP;
    ALTER TABLE catalogs ADD COLUMN IF NOT EXISTS owner_subject text;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'catalogs_owner_subject_format') THEN
        EXECUTE format('ALTER TABLE catalogs ADD CONSTRAINT catalogs_owner_subject_format '
                       'CHECK (owner_subject IS NULL OR owner_subject ~ %L)', pattern);
    END IF;
END
$$;
