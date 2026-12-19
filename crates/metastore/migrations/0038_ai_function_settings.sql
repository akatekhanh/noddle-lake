-- Metastore schema, version 38 (phase 14): a workspace's AI function
-- defaults (business-spec ai.ai_functions, openapi AiFunctionSettings).
--
-- One row per workspace, written by its WORKSPACE_ADMINs and read by its
-- members and by the query gateway's channel. Endpoint names only (M1): a
-- task function calls task_endpoints[<function>], else embedding_endpoint
-- (ai_similarity) or chat_endpoint. Names are not foreign keys: an endpoint
-- dropped later leaves a default that fails at call time as an unknown
-- endpoint. No row means no defaults.

CREATE TABLE workspace_ai_function_settings (
    account_id         uuid NOT NULL REFERENCES accounts (id),
    workspace_id       uuid NOT NULL REFERENCES workspaces (id),
    chat_endpoint      text,
    embedding_endpoint text,
    task_endpoints     jsonb NOT NULL DEFAULT '{}'::jsonb
        CHECK (jsonb_typeof(task_endpoints) = 'object'),
    updated_by         text,
    updated_at         timestamptz,
    PRIMARY KEY (workspace_id)
);

ALTER TABLE workspace_ai_function_settings ENABLE ROW LEVEL SECURITY;
ALTER TABLE workspace_ai_function_settings FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON workspace_ai_function_settings
    USING (account_id = lake_account() AND workspace_id = lake_workspace())
    WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace());
GRANT SELECT, INSERT, UPDATE, DELETE ON workspace_ai_function_settings TO lake_app;

-- A table with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
