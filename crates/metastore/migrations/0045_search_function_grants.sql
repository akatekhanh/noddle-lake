-- 0039 created lake_column_names and lake_search_columns and uses them in
-- expression indexes on tables, but 0029 removed the default EXECUTE grant,
-- so every insert or update of a table row failed for the service logins
-- ("permission denied for function lake_search_columns"). Grant them the
-- way 0029 grants every other function.
GRANT EXECUTE ON FUNCTION lake_column_names(jsonb), lake_search_columns(jsonb)
    TO lake_app, lake_scheduler, lake_platform;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_purger') THEN
        GRANT EXECUTE ON FUNCTION lake_column_names(jsonb), lake_search_columns(jsonb) TO lake_purger;
    END IF;
END
$$;
