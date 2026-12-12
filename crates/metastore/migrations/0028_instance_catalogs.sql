-- Metastore schema, version 28: database instances' catalogs (ADR-032 part 3,
-- AC-FED-01).
--
-- 1. A foreign catalog reads its database through a connection (0027) or,
--    registered by the platform with the instance, through a database
--    instance; exactly one of the two with foreign_database, or none of the
--    three. At most one catalog per instance; the instance row cannot go
--    while its catalog is there (both go in one unit of work).
-- 2. A listing request carries the connection or the instance the same way.
--    The data plane lists an instance's database with a login it issues
--    itself; no secret and no connection is involved.

-- 1.
ALTER TABLE catalogs
    ADD COLUMN database_instance_id uuid REFERENCES database_instances (id),
    DROP CONSTRAINT catalogs_foreign_check,
    ADD CONSTRAINT catalogs_foreign_check CHECK (
        (connection_id IS NULL OR database_instance_id IS NULL)
        AND ((connection_id IS NULL AND database_instance_id IS NULL) = (foreign_database IS NULL))
    );
CREATE UNIQUE INDEX catalogs_database_instance ON catalogs (database_instance_id)
    WHERE database_instance_id IS NOT NULL;

-- 2.
ALTER TABLE foreign_catalog_syncs
    ALTER COLUMN connection_id DROP NOT NULL,
    ADD COLUMN database_instance_id uuid REFERENCES database_instances (id) ON DELETE CASCADE,
    ADD CONSTRAINT foreign_catalog_syncs_source_check CHECK ((connection_id IS NULL) <> (database_instance_id IS NULL));
