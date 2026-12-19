-- Metastore schema, version 36: real sign-in (ADR-016, business-spec
-- identity.rules).
--
-- scim_users.email: a user's email when its userName is not one (SCIM
-- emails[primary]); the token exchange finds a user by its verified email
-- in either column. One user per email in an account.
--
-- principal_logins: the subject binding. The first accepted sign-in of an
-- identity-provider subject binds it to the principal for good: one
-- principal per (account, issuer, subject), one subject per (account,
-- principal, issuer), so a renamed or reused email never takes over
-- another principal. Deleting the user deletes its bindings.
--
-- The account picker (listSignInAccounts) asks every account's directory
-- for an email: lake_scheduler reads the columns it needs, nothing else.

ALTER TABLE scim_users ADD COLUMN email text;
CREATE UNIQUE INDEX scim_users_account_email ON scim_users (account_id, lower(email))
    WHERE email IS NOT NULL;
CREATE INDEX scim_users_sign_in ON scim_users (lower(user_name));
CREATE INDEX scim_users_sign_in_email ON scim_users (lower(email)) WHERE email IS NOT NULL;

CREATE TABLE principal_logins (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    principal_id  uuid NOT NULL REFERENCES scim_users (id) ON DELETE CASCADE,
    issuer        text NOT NULL,
    subject       text NOT NULL,
    bound_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (account_id, issuer, subject),
    UNIQUE (account_id, principal_id, issuer)
);

ALTER TABLE principal_logins ENABLE ROW LEVEL SECURITY;
ALTER TABLE principal_logins FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON principal_logins
    USING (account_id = lake_account()) WITH CHECK (account_id = lake_account());
GRANT SELECT, INSERT, DELETE ON principal_logins TO lake_app;

GRANT SELECT (id, account_id, user_name, email, active) ON scim_users TO lake_scheduler;
CREATE POLICY sign_in ON scim_users FOR SELECT TO lake_scheduler USING (true);

-- A table with account_id after the purge migration (ADR-039).
SELECT lake_purger_cover();
