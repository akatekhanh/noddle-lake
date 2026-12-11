-- Metastore schema, version 3 (phase 3): row filters and column masks
-- (business-spec policies), and the principal directory resolvePolicies reads
-- a data token's subject from.
--
-- Tenant isolation (P-TENANT-01) as in versions 1 and 2: every table carries
-- account_id under FORCE ROW LEVEL SECURITY. Policies follow their table:
-- dropping the table drops them.

-- At most one row filter per table (business-spec policies.rules).
CREATE TABLE row_filters (
    table_id    uuid PRIMARY KEY REFERENCES tables (id) ON DELETE CASCADE,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    expression  text NOT NULL,
    tree        jsonb NOT NULL,
    updated_by  text NOT NULL,
    updated_at  timestamptz NOT NULL DEFAULT now()
);

-- At most one mask per column.
CREATE TABLE column_masks (
    table_id     uuid NOT NULL REFERENCES tables (id) ON DELETE CASCADE,
    column_name  text NOT NULL,
    account_id   uuid NOT NULL REFERENCES accounts (id),
    expression   text NOT NULL,
    tree         jsonb NOT NULL,
    updated_by   text NOT NULL,
    updated_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (table_id, column_name)
);

-- Principal ids (UUIDv5 of the name, the id authorization tuples use) to
-- names. Recorded when the metastore signs a data token, until SCIM users
-- exist (ADR-016); current_user() reads the name from here.
CREATE TABLE principals (
    account_id  uuid NOT NULL REFERENCES accounts (id),
    id          uuid NOT NULL,
    name        text NOT NULL,
    PRIMARY KEY (account_id, id)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['row_filters', 'column_masks', 'principals']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account()) WITH CHECK (account_id = lake_account())', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON row_filters, column_masks, principals TO lake_app;
