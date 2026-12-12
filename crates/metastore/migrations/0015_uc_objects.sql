-- Metastore schema, version 15 (phase 9): the rest of the Unity Catalog
-- securables (business-spec securables, AC-UC-01) - volumes, functions,
-- registered models, storage credentials, external locations, connections
-- and service credentials - in one table keyed by type, plus model versions.
--
-- parent_id is the schema of a schema-level object and the metastore of a
-- metastore-level one; names are unique per type and parent. spec holds the
-- type's own fields (lake_catalog::domain::objects::ObjectSpec) and never a
-- secret: a storage credential keeps its role or access key id, a
-- connection its non-secret options (P-BOUNDARY-01). Grants stay in
-- `grants`, keyed by securable_type. Rows are account-scoped under FORCE ROW
-- LEVEL SECURITY (P-TENANT-01).

CREATE TABLE uc_objects (
    id              uuid PRIMARY KEY,
    account_id      uuid NOT NULL REFERENCES accounts (id),
    kind            text NOT NULL CHECK (kind IN ('volume', 'function', 'registered_model',
                        'storage_credential', 'external_location', 'connection', 'service_credential')),
    metastore_id    uuid NOT NULL REFERENCES metastores (id),
    schema_id       uuid REFERENCES schemas (id),
    parent_id       uuid NOT NULL,
    name            text NOT NULL,
    comment         text,
    spec            jsonb NOT NULL,
    owner           text NOT NULL,
    owner_subject   text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    created_by      text NOT NULL,
    updated_at      timestamptz,
    updated_by      text,
    UNIQUE (kind, parent_id, name),
    CHECK (parent_id = coalesce(schema_id, metastore_id))
);
CREATE INDEX uc_objects_listing ON uc_objects (kind, parent_id, name);

CREATE TABLE uc_model_versions (
    account_id        uuid NOT NULL REFERENCES accounts (id),
    model_id          uuid NOT NULL REFERENCES uc_objects (id) ON DELETE CASCADE,
    version           bigint NOT NULL CHECK (version > 0),
    status            text NOT NULL
                      CHECK (status IN ('PENDING_REGISTRATION', 'READY', 'FAILED_REGISTRATION')),
    source            text NOT NULL,
    storage_location  text NOT NULL,
    run_id            text,
    comment           text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    created_by        text NOT NULL,
    PRIMARY KEY (model_id, version)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['uc_objects', 'uc_model_versions']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account()) WITH CHECK (account_id = lake_account())', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON uc_objects, uc_model_versions TO lake_app;
