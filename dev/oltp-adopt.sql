-- Hands one existing db_* database's user objects from the bootstrap
-- superuser to lake_oltp_admin, so the non-superuser admin login can keep
-- running loads, change feeds and dumps there. dev/oltp-roles.sh runs it as
-- the superuser after `\connect`ing to each database; it is idempotent.
-- REASSIGN OWNED cannot be used: it refuses the bootstrap superuser.
-- One failed ALTER is reported as a WARNING and the rest go on.
DO $adopt$
DECLARE
  su oid := (SELECT oid FROM pg_roles WHERE rolname = current_user);
  adm text := 'lake_oltp_admin';
  r record;
  moved int := 0;
BEGIN
  FOR r IN
    -- Schemas.
    SELECT format('ALTER SCHEMA %I OWNER TO %I', n.nspname, adm) AS stmt
    FROM pg_namespace n
    WHERE n.nspowner = su AND n.nspname NOT IN ('information_schema')
      AND n.nspname NOT LIKE 'pg\_%'
    UNION ALL
    -- Tables, views, materialized views, foreign tables, composite types;
    -- sequences only when no column owns them (those move with the table).
    SELECT format('ALTER %s %I.%I OWNER TO %I',
                  CASE c.relkind WHEN 'v' THEN 'VIEW' WHEN 'm' THEN 'MATERIALIZED VIEW'
                    WHEN 'f' THEN 'FOREIGN TABLE' WHEN 'S' THEN 'SEQUENCE'
                    WHEN 'c' THEN 'TYPE' ELSE 'TABLE' END,
                  n.nspname, c.relname, adm)
    FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
    WHERE c.relowner = su AND c.relkind IN ('r', 'p', 'v', 'm', 'f', 'S', 'c')
      AND n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\_%'
      AND NOT (c.relkind = 'S' AND EXISTS (
        SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass
          AND d.objid = c.oid AND d.deptype IN ('a', 'i')))
      AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass
        AND d.objid = c.oid AND d.deptype = 'e')
    UNION ALL
    -- Functions and procedures (aggregates too, through ROUTINE).
    SELECT format('ALTER ROUTINE %s OWNER TO %I', p.oid::regprocedure, adm)
    FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
    WHERE p.proowner = su AND n.nspname <> 'information_schema'
      AND n.nspname NOT LIKE 'pg\_%'
      AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_proc'::regclass
        AND d.objid = p.oid AND d.deptype = 'e')
    UNION ALL
    -- Enums, domains and ranges (array, row and multirange types follow).
    SELECT format('ALTER %s %I.%I OWNER TO %I',
                  CASE t.typtype WHEN 'd' THEN 'DOMAIN' ELSE 'TYPE' END,
                  n.nspname, t.typname, adm)
    FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace
    WHERE t.typowner = su AND t.typtype IN ('e', 'd', 'r')
      AND n.nspname <> 'information_schema' AND n.nspname NOT LIKE 'pg\_%'
      AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_type'::regclass
        AND d.objid = t.oid AND d.deptype = 'e')
    UNION ALL
    -- Change-feed publications.
    SELECT format('ALTER PUBLICATION %I OWNER TO %I', p.pubname, adm)
    FROM pg_publication p WHERE p.pubowner = su
  LOOP
    BEGIN
      EXECUTE r.stmt;
      moved := moved + 1;
    EXCEPTION WHEN OTHERS THEN
      RAISE WARNING '%: % (SQLSTATE %)', current_database(), r.stmt, SQLSTATE;
    END;
  END LOOP;
  IF moved > 0 THEN
    RAISE NOTICE '%: % objects handed to %', current_database(), moved, adm;
  END IF;
END
$adopt$;
