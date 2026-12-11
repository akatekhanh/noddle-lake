-- Metastore schema, version 5 (phase-3 follow-up): database instance ACLs
-- (business-spec workspace_objects.database_instance, AC-OLTP-05).
--
-- Rows record CAN_USE / CAN_MANAGE grants to users and groups; the owner is
-- database_instances.owner and is never a row here. Every row has a matching
-- OpenFGA tuple written through fga_outbox in the same transaction
-- (P-SOT-02). Deleting the instance deletes its rows.

CREATE TABLE database_instance_acl (
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid NOT NULL REFERENCES workspaces (id),
    instance_id   uuid NOT NULL REFERENCES database_instances (id) ON DELETE CASCADE,
    principal     text NOT NULL,
    level         text NOT NULL CHECK (level IN ('CAN_USE', 'CAN_MANAGE')),
    PRIMARY KEY (instance_id, principal, level)
);

ALTER TABLE database_instance_acl ENABLE ROW LEVEL SECURITY;
ALTER TABLE database_instance_acl FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON database_instance_acl
    USING (account_id = lake_account() AND workspace_id = lake_workspace())
    WITH CHECK (account_id = lake_account() AND workspace_id = lake_workspace());

GRANT SELECT, INSERT, DELETE ON database_instance_acl TO lake_app;
