-- Metastore schema, version 21 (data-plane secret follow-ups, P-BOUNDARY-01).
--
-- 1. Connection secret options (openapi putConnectionSecrets): the query
--    gateway stores the values in its data plane; the control plane keeps
--    only the option names and the time of the last put, per connection and
--    data plane (Connection.secret_options: a workspace on another data
--    plane needs them put there too).
-- 2. Deleted secret namespaces: deleting a secret scope or a connection
--    leaves a tombstone (`scope-<id>` / `connection-<id>`, written by a
--    trigger in the deleting transaction). The control plane cannot call
--    a data plane (outbound only), so each query gateway reads the
--    tombstones after its cursor through its channel (role lake_scheduler,
--    every account) and removes the values it holds. Ids only, never a
--    value.

-- 1.
CREATE TABLE connection_secret_options (
    account_id     uuid NOT NULL REFERENCES accounts (id),
    connection_id  uuid NOT NULL REFERENCES uc_objects (id) ON DELETE CASCADE,
    data_plane_id  uuid NOT NULL,
    name           text NOT NULL,
    updated_at     bigint NOT NULL,
    PRIMARY KEY (connection_id, data_plane_id, name)
);

-- 2.
CREATE TABLE secret_namespace_deletions (
    seq         bigserial PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    namespace   text NOT NULL CHECK (namespace ~
        '^(scope|connection)-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'),
    deleted_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX secret_namespace_deletions_by_account ON secret_namespace_deletions (account_id, seq);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['connection_secret_options', 'secret_namespace_deletions']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account()) WITH CHECK (account_id = lake_account())', t);
    END LOOP;
END
$$;
CREATE POLICY scheduler ON secret_namespace_deletions FOR SELECT TO lake_scheduler USING (true);

GRANT SELECT, INSERT, UPDATE, DELETE ON connection_secret_options TO lake_app;
GRANT INSERT ON secret_namespace_deletions TO lake_app;
GRANT USAGE ON SEQUENCE secret_namespace_deletions_seq_seq TO lake_app;
GRANT SELECT ON secret_namespace_deletions TO lake_scheduler;

CREATE FUNCTION secret_namespace_deleted() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    INSERT INTO secret_namespace_deletions (account_id, namespace)
    VALUES (OLD.account_id, TG_ARGV[0] || '-' || OLD.id::text);
    RETURN OLD;
END
$$;

CREATE TRIGGER secret_scope_deleted
    AFTER DELETE ON secret_scopes
    FOR EACH ROW EXECUTE FUNCTION secret_namespace_deleted('scope');

CREATE TRIGGER connection_deleted
    AFTER DELETE ON uc_objects
    FOR EACH ROW WHEN (OLD.kind = 'connection')
    EXECUTE FUNCTION secret_namespace_deleted('connection');
