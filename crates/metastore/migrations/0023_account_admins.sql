-- Metastore schema, version 23: the account_admin role as rows (business-spec
-- actors.account_admin, identity_objects; AC-ID-03).
--
-- An account admin is a user (by user name), a service principal (by
-- application id) or a group (by id: a group can be renamed). The
-- `account:<id> admin` tuple follows the row through the outbox, written
-- by the change that adds or removes it. A removed holder keeps its row
-- with removed_at, so a configured admin (LAKE_ACCOUNT_ADMINS) that an
-- account admin removed is not given the role again at the next start.
--
-- Backfill: each account's first admin; the metastore records the
-- configured admins of its bootstrap account at start. Their tuples exist
-- already (written at provisioning), so nothing is enqueued here.

CREATE TABLE account_admins (
    account_id      uuid NOT NULL REFERENCES accounts (id),
    principal_type  text NOT NULL CHECK (principal_type IN ('user', 'service_principal', 'group')),
    principal       text NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    created_by      text NOT NULL,
    removed_at      timestamptz,
    removed_by      text,
    PRIMARY KEY (account_id, principal_type, principal)
);

INSERT INTO account_admins (account_id, principal_type, principal, created_by)
SELECT id, 'user', first_admin, 'migration 0023'
FROM accounts
WHERE first_admin IS NOT NULL AND first_admin <> ''
ON CONFLICT DO NOTHING;

ALTER TABLE account_admins ENABLE ROW LEVEL SECURITY;
ALTER TABLE account_admins FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON account_admins
    USING (account_id = lake_account()) WITH CHECK (account_id = lake_account());

GRANT SELECT, INSERT, UPDATE ON account_admins TO lake_app;
