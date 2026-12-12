-- Metastore schema, version 16 (phase 9): identities and workspace objects
-- (business-spec identity_objects, entitlements, permissions_api,
-- workspace_objects compute_policy, secret_scope and tokens).
--
-- No secret is stored: client secrets and personal access tokens keep only
-- a SHA-256 hash (and a short hint), secret values live in the workspace's
-- data plane and only their key names are recorded here (P-BOUNDARY-01).
-- Every table is account-scoped under FORCE ROW LEVEL SECURITY
-- (P-TENANT-01); workspace rows carry their workspace id.
--
-- Tuples: account admins manage every group and service principal through
-- `account:<id> account group:<id>` (authz/model.fga); the tokens object of
-- each workspace is `tokens:<workspace id>`, linked by
-- `workspace:<id> workspace tokens:<id>`. New rows get them through the
-- outbox; this enqueues them for every group and workspace that existed
-- before (re-applying a tuple is a no-op, as in migration 0006).

CREATE TABLE scim_users (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    user_name     text NOT NULL,
    display_name  text,
    active        boolean NOT NULL DEFAULT true,
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (account_id, user_name)
);

CREATE TABLE service_principals (
    id              uuid PRIMARY KEY,
    account_id      uuid NOT NULL REFERENCES accounts (id),
    application_id  uuid NOT NULL UNIQUE,
    display_name    text NOT NULL,
    active          boolean NOT NULL DEFAULT true,
    created_at      timestamptz NOT NULL DEFAULT now(),
    created_by      text NOT NULL
);

CREATE TABLE sp_secrets (
    id          uuid PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    sp_id       uuid NOT NULL REFERENCES service_principals (id) ON DELETE CASCADE,
    hash        text NOT NULL,
    hint        text NOT NULL,
    created_at  timestamptz NOT NULL,
    expires_at  timestamptz NOT NULL
);
CREATE INDEX sp_secrets_by_sp ON sp_secrets (sp_id);

-- Roles on a group or service principal (rule sets): target_id is the
-- group's or service principal's id.
CREATE TABLE identity_roles (
    account_id  uuid NOT NULL REFERENCES accounts (id),
    target_id   uuid NOT NULL,
    role        text NOT NULL CHECK (role IN ('GROUP_MANAGER', 'GROUP_ASSUMER',
                    'SERVICE_PRINCIPAL_MANAGER', 'SERVICE_PRINCIPAL_USER')),
    principal   text NOT NULL,
    subject     text NOT NULL,
    PRIMARY KEY (target_id, role, principal)
);

CREATE TABLE workspace_assignments (
    account_id      uuid NOT NULL REFERENCES accounts (id),
    workspace_id    uuid NOT NULL REFERENCES workspaces (id),
    principal       text NOT NULL,
    principal_type  text NOT NULL CHECK (principal_type IN ('user', 'service_principal', 'group')),
    entitlements    text[] NOT NULL,
    PRIMARY KEY (workspace_id, principal)
);

CREATE TABLE personal_access_tokens (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    owner         text NOT NULL,
    hash          text NOT NULL,
    comment       text,
    created_at    timestamptz NOT NULL,
    expires_at    timestamptz
);
CREATE INDEX personal_access_tokens_owner ON personal_access_tokens (workspace_id, owner);

CREATE TABLE compute_policies (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    name          text NOT NULL,
    spec          jsonb NOT NULL,
    UNIQUE (workspace_id, name)
);

CREATE TABLE secret_scopes (
    id            uuid PRIMARY KEY,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    name          text NOT NULL,
    created_by    text NOT NULL,
    created_at    timestamptz NOT NULL,
    UNIQUE (workspace_id, name)
);

-- Key names only; the values are in the data plane.
CREATE TABLE secret_keys (
    account_id  uuid NOT NULL REFERENCES accounts (id),
    scope_id    uuid NOT NULL REFERENCES secret_scopes (id) ON DELETE CASCADE,
    key         text NOT NULL,
    updated_at  bigint NOT NULL,
    PRIMARY KEY (scope_id, key)
);

-- ACL rows of compute policies, secret scopes and tokens objects, the
-- source of their g_* tuples.
CREATE TABLE workspace_object_acl (
    account_id   uuid NOT NULL REFERENCES accounts (id),
    object_type  text NOT NULL CHECK (object_type IN ('compute_policy', 'secret_scope', 'tokens')),
    object_id    uuid NOT NULL,
    principal    text NOT NULL,
    level        text NOT NULL,
    subject      text NOT NULL,
    PRIMARY KEY (object_type, object_id, principal, level)
);

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['scim_users', 'service_principals', 'sp_secrets', 'identity_roles',
        'workspace_assignments', 'personal_access_tokens', 'compute_policies', 'secret_scopes',
        'secret_keys', 'workspace_object_acl']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant ON %I USING (account_id = lake_account()) WITH CHECK (account_id = lake_account())', t);
    END LOOP;
END
$$;

GRANT SELECT, INSERT, UPDATE, DELETE ON scim_users, service_principals, sp_secrets, identity_roles,
    workspace_assignments, personal_access_tokens, compute_policies, secret_scopes, secret_keys,
    workspace_object_acl TO lake_app;

-- Tuple backfill for the groups and workspaces that predate this version.
ALTER TABLE groups NO FORCE ROW LEVEL SECURITY;
ALTER TABLE workspaces NO FORCE ROW LEVEL SECURITY;
ALTER TABLE fga_outbox NO FORCE ROW LEVEL SECURITY;

INSERT INTO fga_outbox (account_id, batch_id, op, fga_user, relation, object)
SELECT g.account_id, b.batch_id, 'write', 'account:' || g.account_id, 'account', 'group:' || g.id
FROM groups g
JOIN (SELECT id AS account_id, gen_random_uuid() AS batch_id FROM accounts) b USING (account_id)
ORDER BY g.account_id, g.id;

INSERT INTO fga_outbox (account_id, batch_id, op, fga_user, relation, object)
SELECT w.account_id, b.batch_id, 'write', 'workspace:' || w.id, 'workspace', 'tokens:' || w.id
FROM workspaces w
JOIN (SELECT id AS account_id, gen_random_uuid() AS batch_id FROM accounts) b USING (account_id)
ORDER BY w.account_id, w.id;

ALTER TABLE groups FORCE ROW LEVEL SECURITY;
ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;
ALTER TABLE fga_outbox FORCE ROW LEVEL SECURITY;
