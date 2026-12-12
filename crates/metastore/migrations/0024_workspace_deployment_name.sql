-- Metastore schema, version 24: workspace deployment names
-- (architecture.yaml#web_app.hosts). Each workspace console has its own host
-- <deployment_name>.<domain>, so the name is a DNS label, unique across the
-- platform (not per account), set at creation and never changed.
--
-- Backfill: the createWorkspace default - the workspace name lowercased with
-- any character a DNS label cannot hold (`_` included) as `-`, cut to 32,
-- hyphens trimmed (empty: `ws`), then `-` and six random lowercase letters
-- or digits. The suffix subquery references the row, so it runs per row.

ALTER TABLE workspaces ADD COLUMN deployment_name text;

-- Every tenant's rows, like the backfill of version 16.
ALTER TABLE workspaces NO FORCE ROW LEVEL SECURITY;

UPDATE workspaces w
SET deployment_name =
    coalesce(nullif(trim(BOTH '-' FROM left(regexp_replace(lower(w.name), '[^a-z0-9]', '-', 'g'), 32)), ''), 'ws')
    || '-'
    || (SELECT string_agg(substr('abcdefghijklmnopqrstuvwxyz0123456789', 1 + floor(random() * 36)::int, 1), '' ORDER BY g)
        FROM generate_series(1, 6) AS g
        WHERE w.id IS NOT NULL)
WHERE w.deployment_name IS NULL;

ALTER TABLE workspaces FORCE ROW LEVEL SECURITY;

ALTER TABLE workspaces ALTER COLUMN deployment_name SET NOT NULL;
ALTER TABLE workspaces ADD CONSTRAINT workspaces_deployment_name_key UNIQUE (deployment_name);
ALTER TABLE workspaces ADD CONSTRAINT workspaces_deployment_name_label CHECK (
    deployment_name ~ '^[a-z0-9][a-z0-9-]{1,38}[a-z0-9]$'
    AND deployment_name NOT IN ('platform', 'admin', 'www', 'api', 'auth', 'static', 'docs')
);
