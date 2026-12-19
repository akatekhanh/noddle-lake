-- Metastore schema, version 43 (phase 16, P16a): Q&A spaces (business-spec
-- ai.qa_spaces, workspace_objects qa_space).
--
-- 1. qa_spaces: one JSONB definition per space (openapi QaSpaceDefinition) -
--    title, description, warehouse, chat endpoint, assets by full name,
--    instructions, trusted queries, sample questions and benchmarks - checked
--    by the metastore before it is written (M1). Questions, answers,
--    conversations and feedback live in the AI gateway (data plane); no row an
--    answer returns is ever stored here. title mirrors the definition's for
--    the listing order.
-- 2. qa_space_acl: CAN_VIEW / CAN_RUN / CAN_EDIT / CAN_MANAGE rows, the source
--    of the qa_space g_* tuples (P-SOT-02); the owner is a column, never a row.
--
-- Both tables are workspace-scoped under FORCE ROW LEVEL SECURITY like
-- dashboards.

CREATE TABLE qa_spaces (
    id                uuid PRIMARY KEY,
    account_id        uuid NOT NULL REFERENCES accounts (id),
    workspace_id      uuid NOT NULL REFERENCES workspaces (id),
    title             text NOT NULL,
    owner             text NOT NULL,
    definition        jsonb NOT NULL CHECK (jsonb_typeof(definition) = 'object'),
    created_at        timestamptz NOT NULL DEFAULT now(),
    created_by        text NOT NULL,
    updated_at        timestamptz NOT NULL DEFAULT now(),
    updated_by        text NOT NULL
);
CREATE INDEX qa_spaces_listing ON qa_spaces (workspace_id, title, id);

CREATE TABLE qa_space_acl (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    space_id      uuid NOT NULL REFERENCES qa_spaces (id) ON DELETE CASCADE,
    principal     text NOT NULL,
    level         text NOT NULL CHECK (level IN ('CAN_VIEW', 'CAN_RUN', 'CAN_EDIT', 'CAN_MANAGE')),
    subject       text CHECK (subject IS NULL OR subject ~
        '^(user:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|group:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}#member)$'),
    PRIMARY KEY (space_id, principal, level)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['qa_spaces', 'qa_space_acl']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account() AND workspace_id = lake_workspace()) '
            'WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace())', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON qa_spaces, qa_space_acl TO lake_app;

-- Tables with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
