-- Metastore schema, version 47 (phase 17, P17c): online tables
-- (business-spec ai.feature_serving).
--
-- online_tables: a synced table (lake -> operational Postgres) published
-- from a feature table, one per feature table and workspace. The synced
-- table keeps every other fact (instance, target, mode, snapshots, job);
-- deleting it (deleteSyncedTable) removes the mark with it. Feature specs
-- need no table: they are uc_objects of kind FUNCTION whose spec is
-- {"type": "feature_spec", ...} (lake-catalog ObjectSpec::FeatureSpec).

CREATE TABLE online_tables (
    synced_table_id   uuid PRIMARY KEY REFERENCES synced_tables (id) ON DELETE CASCADE,
    account_id        uuid NOT NULL REFERENCES accounts (id),
    workspace_id      uuid NOT NULL REFERENCES workspaces (id),
    feature_table_id  uuid NOT NULL,
    created_by        text NOT NULL,
    created_at        timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id, feature_table_id)
);

ALTER TABLE online_tables ENABLE ROW LEVEL SECURITY;
ALTER TABLE online_tables FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON online_tables
    USING (account_id = lake_account() AND workspace_id = lake_workspace())
    WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace());

GRANT SELECT, INSERT, DELETE ON online_tables TO lake_app;

-- Tables with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
