-- Metastore schema, version 33: the account purge (ADR-039, DB4).
--
-- The purge deletes an account's control-plane rows as lake_purger: a
-- NOLOGIN/LOGIN role made by dev/postgres-init.sql (fresh volume) and
-- dev/db-roles.sh (existing one), NOSUPERUSER, NOBYPASSRLS, member of
-- nothing. It sees exactly one account's rows: policy `purger` on every
-- table with account_id lets it reach the account set in lake.account_id,
-- in any workspace. The tenant tables are read from the catalog at run time;
-- a table lake_purger cannot reach stops the purge before it deletes
-- anything (domain purge_plan, NotCovered).
--
-- Migrations run as lake_owner and cannot create roles, so the grants and
-- policies are in lake_purger_cover(): run here when the role exists, and by
-- dev/db-roles.sh once it does. A later migration that adds a table with
-- account_id ends with `SELECT lake_purger_cover();` (unit test).

CREATE FUNCTION lake_purger_cover() RETURNS integer
LANGUAGE plpgsql AS $$
DECLARE
    t record;
    n integer := 0;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_purger') THEN
        RETURN -1;
    END IF;
    EXECUTE format('GRANT CONNECT ON DATABASE %I TO lake_purger', current_database());
    GRANT USAGE ON SCHEMA public TO lake_purger;
    -- Policies and triggers run as the querying role.
    GRANT EXECUTE ON ALL FUNCTIONS IN SCHEMA public TO lake_purger;
    REVOKE EXECUTE ON FUNCTION lake_purger_cover() FROM lake_purger;
    GRANT USAGE ON ALL SEQUENCES IN SCHEMA public TO lake_purger;
    -- The account row stays as the tombstone: only these columns change.
    GRANT SELECT ON accounts TO lake_purger;
    GRANT UPDATE (status, display_name, first_admin, fga_store, default_workspace_id,
                  deployment_token_hash, reported_usage, updated_at) ON accounts TO lake_purger;
    -- Written by triggers on delete (deleted secret namespaces) and on a
    -- task run's job change.
    GRANT INSERT ON secret_namespace_deletions, workflow_task_jobs TO lake_purger;
    FOR t IN
        SELECT c.oid::regclass AS name, c.oid
        FROM pg_class c
        JOIN pg_namespace ns ON ns.oid = c.relnamespace
        WHERE ns.nspname = 'public' AND c.relkind IN ('r', 'p') AND NOT c.relispartition
          AND EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid
                      AND a.attname = 'account_id' AND NOT a.attisdropped)
    LOOP
        EXECUTE format('GRANT SELECT, UPDATE, DELETE ON %s TO lake_purger', t.name);
        IF NOT EXISTS (SELECT 1 FROM pg_policy WHERE polrelid = t.oid AND polname = 'purger') THEN
            EXECUTE format(
                'CREATE POLICY purger ON %s TO lake_purger '
                'USING (account_id = lake_account()) WITH CHECK (account_id = lake_account())',
                t.name);
        END IF;
        n := n + 1;
    END LOOP;
    RETURN n;
END
$$;
REVOKE ALL ON FUNCTION lake_purger_cover() FROM PUBLIC;

SELECT lake_purger_cover();

-- The purge's deleted-secrets tombstone `account-<id>`: the gateways destroy
-- the account's data key on it (secret_sweep), next to the scope and
-- connection tombstones they already act on.
ALTER TABLE secret_namespace_deletions DROP CONSTRAINT secret_namespace_deletions_namespace_check;
ALTER TABLE secret_namespace_deletions ADD CONSTRAINT secret_namespace_deletions_namespace_check
    CHECK (namespace ~ '^(scope|connection|account)-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$');

-- One row per purged account: where the run is, its report, and the lease
-- of the process running it (resumable; application/platform/purge.rs).
CREATE TABLE platform.account_purges (
    account_id    uuid PRIMARY KEY REFERENCES accounts (id),
    account_name  text NOT NULL,
    mode          text NOT NULL,
    origin        text NOT NULL CHECK (origin IN ('closure', 'dev_fixture')),
    step          text NOT NULL
                  CHECK (step IN ('freeze', 'data_plane', 'authz', 'records', 'verify', 'done')),
    started_at    timestamptz NOT NULL,
    updated_at    timestamptz NOT NULL,
    finished_at   timestamptz,
    last_error    text,
    report        jsonb NOT NULL DEFAULT '{}',
    lease_holder  uuid,
    lease_until   timestamptz
);
GRANT SELECT, INSERT, UPDATE ON platform.account_purges TO lake_platform;

-- An authorization store belongs to one account (ADR-024, ADR-039): the
-- purge deletes the store of the account it purges, so no new account may
-- take a store another one uses. Accounts that already share one keep it;
-- the purge deletes only their own tuples there.
CREATE FUNCTION accounts_fga_store_unique() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('accounts.fga_store:' || NEW.fga_store));
    IF EXISTS (SELECT 1 FROM accounts WHERE fga_store = NEW.fga_store AND id <> NEW.id) THEN
        RAISE EXCEPTION 'authorization store % already belongs to another account', NEW.fga_store
            USING ERRCODE = 'unique_violation';
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION accounts_fga_store_unique() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION accounts_fga_store_unique() TO lake_app, lake_scheduler, lake_platform;

CREATE TRIGGER accounts_fga_store_insert BEFORE INSERT ON accounts
    FOR EACH ROW WHEN (NEW.fga_store IS NOT NULL)
    EXECUTE FUNCTION accounts_fga_store_unique();
CREATE TRIGGER accounts_fga_store_update BEFORE UPDATE OF fga_store ON accounts
    FOR EACH ROW WHEN (NEW.fga_store IS DISTINCT FROM OLD.fga_store AND NEW.fga_store IS NOT NULL)
    EXECUTE FUNCTION accounts_fga_store_unique();
