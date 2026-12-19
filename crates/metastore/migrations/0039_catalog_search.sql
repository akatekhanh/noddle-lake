-- Metastore schema, version 39 (phase 14): catalog search (searchObjects,
-- business-spec catalog_search).
--
-- 1. lake_column_names(metadata): the top-level column names of a table's
--    current Iceberg schema (as lake_search_columns' input and the result's
--    matched columns); lake_search_columns(metadata): the same, lowercase,
--    one per line, for LIKE matching. Both IMMUTABLE, so they can be indexed.
-- 2. Trigram indexes (pg_trgm) on the lowercase names, comments and column
--    names search matches with LIKE '%term%'. pg_trgm is a trusted
--    extension; where it cannot be created (no CREATE on the database, a
--    build without contrib) the indexes are skipped with a notice and search
--    still answers, by scanning.
--
-- No new table: search reads the tenant tables under their row-level
-- security, as the calling unit of work.

CREATE FUNCTION lake_column_names(metadata jsonb) RETURNS text[]
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    AS $$
    SELECT coalesce(array_agg(f ->> 'name' ORDER BY ord), '{}')
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(metadata -> 'schemas') = 'array' THEN metadata -> 'schemas' ELSE '[]'::jsonb END
    ) AS s
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(s -> 'fields') = 'array' THEN s -> 'fields' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS fields(f, ord)
    WHERE (s ->> 'schema-id') = coalesce(metadata ->> 'current-schema-id', '0')
      AND f ->> 'name' IS NOT NULL
    $$;

-- Self-contained (pg_catalog functions only): index builds run with a
-- restricted search_path, so it must not call lake_column_names.
CREATE FUNCTION lake_search_columns(metadata jsonb) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    AS $$
    SELECT coalesce(lower(string_agg(f ->> 'name', E'\n' ORDER BY ord)), '')
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(metadata -> 'schemas') = 'array' THEN metadata -> 'schemas' ELSE '[]'::jsonb END
    ) AS s
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(s -> 'fields') = 'array' THEN s -> 'fields' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS fields(f, ord)
    WHERE (s ->> 'schema-id') = coalesce(metadata ->> 'current-schema-id', '0')
      AND f ->> 'name' IS NOT NULL
    $$;

DO $$
BEGIN
    BEGIN
        CREATE EXTENSION IF NOT EXISTS pg_trgm;
    EXCEPTION WHEN others THEN
        RAISE NOTICE 'pg_trgm is not available (%); catalog search scans instead', SQLERRM;
        RETURN;
    END;
    CREATE INDEX catalogs_search_name ON catalogs USING gin (lower(name) gin_trgm_ops);
    CREATE INDEX catalogs_search_comment ON catalogs USING gin (lower(comment) gin_trgm_ops);
    CREATE INDEX schemas_search_name ON schemas USING gin (lower(name) gin_trgm_ops);
    CREATE INDEX schemas_search_comment ON schemas USING gin (lower(comment) gin_trgm_ops);
    CREATE INDEX tables_search_name ON tables USING gin (lower(name) gin_trgm_ops);
    CREATE INDEX tables_search_comment ON tables USING gin (lower(comment) gin_trgm_ops);
    CREATE INDEX tables_search_columns ON tables USING gin (lake_search_columns(metadata) gin_trgm_ops);
    CREATE INDEX uc_objects_search_name ON uc_objects USING gin (lower(name) gin_trgm_ops);
    CREATE INDEX uc_objects_search_comment ON uc_objects USING gin (lower(comment) gin_trgm_ops);
    CREATE INDEX serving_endpoints_search_name ON serving_endpoints USING gin (lower(name) gin_trgm_ops);
    CREATE INDEX vector_indexes_search_name ON vector_indexes USING gin (lower(name) gin_trgm_ops);
END
$$;
