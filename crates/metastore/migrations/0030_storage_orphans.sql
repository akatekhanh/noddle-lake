-- Metastore schema, version 30: managed storage left behind by a drop (R-21).
--
-- deleteCatalog removes a catalog's rows, grants and tuples but deletes no
-- object in storage. Each managed prefix it held (the catalog's storage
-- root, and any managed table, volume or model prefix outside that root) is
-- recorded here for the account purge or an orphan reconciler to remove
-- later; removed_at is set when one does. External data (external tables
-- and volumes, external locations) is never recorded: it is the customer's.

CREATE TABLE storage_orphans (
    id              uuid PRIMARY KEY,
    account_id      uuid NOT NULL REFERENCES accounts (id),
    location        text NOT NULL,
    securable_type  text NOT NULL CHECK (securable_type IN ('catalog', 'table', 'volume', 'registered_model')),
    securable_id    uuid NOT NULL,
    full_name       text NOT NULL,
    reason          text NOT NULL,
    recorded_at     timestamptz NOT NULL DEFAULT now(),
    recorded_by     text NOT NULL,
    removed_at      timestamptz
);
CREATE INDEX storage_orphans_account ON storage_orphans (account_id, recorded_at);
CREATE INDEX storage_orphans_pending ON storage_orphans (recorded_at) WHERE removed_at IS NULL;

ALTER TABLE storage_orphans ENABLE ROW LEVEL SECURITY;
ALTER TABLE storage_orphans FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON storage_orphans
    USING (account_id = lake_account()) WITH CHECK (account_id = lake_account());

GRANT SELECT, INSERT ON storage_orphans TO lake_app;
