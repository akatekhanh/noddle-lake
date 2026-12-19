-- Metastore schema, version 41 (phase 15, P15a): metric views (business-spec
-- metric_views).
--
-- A metric view is a `tables` row with table_type METRIC_VIEW (so grants,
-- ownership, READ METADATA, listings and search treat it as a table entry)
-- plus one metric_views row: the YAML as written, the parsed definition
-- (openapi MetricViewSpec) and the tables it reads (lineage). Definitions
-- only (M1); the rows a query over the view returns never come here. The
-- row goes with its table entry.

CREATE TABLE metric_views (
    table_id     uuid PRIMARY KEY REFERENCES tables (id) ON DELETE CASCADE,
    account_id   uuid NOT NULL REFERENCES accounts (id),
    yaml         text NOT NULL CHECK (octet_length(yaml) <= 65536),
    definition   jsonb NOT NULL CHECK (jsonb_typeof(definition) = 'object'),
    sources      text[] NOT NULL DEFAULT '{}',
    updated_at   timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE metric_views ENABLE ROW LEVEL SECURITY;
ALTER TABLE metric_views FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON metric_views
    USING (account_id = lake_account())
    WITH CHECK (account_id = lake_account());
GRANT SELECT, INSERT, UPDATE, DELETE ON metric_views TO lake_app;

-- A table with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
