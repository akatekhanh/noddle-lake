-- Metastore schema, version 27: foreign catalogs (ADR-032, AC-FED-01).
--
-- 1. A foreign catalog keeps the connection it mirrors and the remote
--    database (CreateCatalog connection_name, options.database); both or
--    neither. A connection with foreign catalogs cannot be deleted.
-- 2. Listing state per foreign catalog. The control plane never connects to
--    the remote database: a stale listing leaves a request here (with the
--    connection's non-secret options, never a secret), a query gateway
--    claims it through its channel (role lake_scheduler, every account),
--    lists the database in its data plane and reports schemas, tables and
--    column types back, which land as ordinary schema and table rows.

-- 1.
ALTER TABLE catalogs
    ADD COLUMN connection_id uuid REFERENCES uc_objects (id),
    ADD COLUMN foreign_database text,
    ADD CONSTRAINT catalogs_foreign_check CHECK ((connection_id IS NULL) = (foreign_database IS NULL));

-- 2.
CREATE TABLE foreign_catalog_syncs (
    catalog_id       uuid PRIMARY KEY REFERENCES catalogs (id) ON DELETE CASCADE,
    account_id       uuid NOT NULL REFERENCES accounts (id),
    workspace_id     uuid NOT NULL,
    connection_id    uuid NOT NULL REFERENCES uc_objects (id) ON DELETE CASCADE,
    connection_type  text NOT NULL CHECK (connection_type IN ('POSTGRESQL', 'MYSQL')),
    options          jsonb NOT NULL DEFAULT '{}',
    database         text NOT NULL,
    requested_at     timestamptz,
    claimed_at       timestamptz,
    synced_at        timestamptz,
    error            text
);
CREATE INDEX foreign_catalog_syncs_pending ON foreign_catalog_syncs (requested_at)
    WHERE requested_at IS NOT NULL;

ALTER TABLE foreign_catalog_syncs ENABLE ROW LEVEL SECURITY;
ALTER TABLE foreign_catalog_syncs FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON foreign_catalog_syncs
    USING (account_id = lake_account()) WITH CHECK (account_id = lake_account());
CREATE POLICY scheduler ON foreign_catalog_syncs TO lake_scheduler USING (true) WITH CHECK (true);

GRANT SELECT, INSERT, UPDATE, DELETE ON foreign_catalog_syncs TO lake_app;
GRANT SELECT, UPDATE ON foreign_catalog_syncs TO lake_scheduler;
