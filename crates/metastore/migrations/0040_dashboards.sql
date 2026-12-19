-- Metastore schema, version 40 (phase 15, P15c): dashboards (business-spec
-- dashboards, workspace_objects dashboard).
--
-- 1. dashboards: the draft definition and, once published, its published
--    copy - each one JSONB document (openapi DashboardDefinition), checked
--    by the metastore before it is written. Datasets carry SQL and
--    parameter names (M1); no row a dataset returns is ever stored here.
--    title mirrors the draft's title for the listing order.
-- 2. dashboard_acl: CAN_VIEW / CAN_RUN / CAN_EDIT / CAN_MANAGE rows, the
--    source of the dashboard g_* tuples (P-SOT-02); the owner is a column,
--    never a row.
--
-- Both tables are workspace-scoped under FORCE ROW LEVEL SECURITY like
-- workflows. The refresh schedule lives inside the definition and runs
-- nothing yet, so no schedule table exists (architecture rollout phase_15).

CREATE TABLE dashboards (
    id                uuid PRIMARY KEY,
    account_id        uuid NOT NULL REFERENCES accounts (id),
    workspace_id      uuid NOT NULL REFERENCES workspaces (id),
    title             text NOT NULL,
    owner             text NOT NULL,
    draft             jsonb NOT NULL CHECK (jsonb_typeof(draft) = 'object'),
    published         jsonb CHECK (published IS NULL OR jsonb_typeof(published) = 'object'),
    published_at      timestamptz,
    published_by      text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    created_by        text NOT NULL,
    updated_at        timestamptz NOT NULL DEFAULT now(),
    updated_by        text NOT NULL,
    CHECK ((published IS NULL) = (published_at IS NULL) AND (published IS NULL) = (published_by IS NULL))
);
CREATE INDEX dashboards_listing ON dashboards (workspace_id, title, id);

CREATE TABLE dashboard_acl (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    dashboard_id  uuid NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    principal     text NOT NULL,
    level         text NOT NULL CHECK (level IN ('CAN_VIEW', 'CAN_RUN', 'CAN_EDIT', 'CAN_MANAGE')),
    subject       text CHECK (subject IS NULL OR subject ~
        '^(user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|group:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}#member)$'),
    PRIMARY KEY (dashboard_id, principal, level)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['dashboards', 'dashboard_acl']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON dashboards, dashboard_acl TO lake_app;

-- Tables with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
