-- Metastore schema, version 26 (phase 11, business-spec platform_operations):
-- the platform's own records beyond the tenant registry. ADR-034 is open, so
-- this is its default - metering and system.billing.usage only: no price
-- books, invoices or payments.
--
-- 1. Account lifecycle: trial, active, suspended, closing, deleted. Closing
--    is requested by an account admin and confirmed by a PLATFORM_ADMIN; the
--    export window and the purge stub live in account_closures.
-- 2. usage_records: the usage ledger, one row per record id (idempotent:
--    a repeated record is ignored), bucketed hourly and attributed to
--    account, workspace, meter keys, compute, job and run-as principal.
--    seq is the system.billing.usage export cursor. usage_rollups holds how
--    far each source has been rolled up.
-- 3. platform_audit: every staff action - who, which account, before and
--    after. Append-only.
-- 4. support_access: staff requests for read-only access to an account,
--    approved or denied by the account's admins, time-bound (at most 72 h).
-- 5. platform_notices: banners to all accounts or chosen ones.
-- 6. Fleet: agent status snapshots (version, last seen), releases by
--    channel and ring, each account's ring and maintenance window, and
--    feature flags per account.
--
-- These are platform-plane records, so they live in their own schema
-- `platform` (the default of the coming ADR-035: one database for now, a
-- separate platform database later - a dump and restore of this schema).
-- The tenant roles lake_app and lake_scheduler get nothing on it. A new
-- NOLOGIN role lake_platform (NOBYPASSRLS, reached by SET ROLE from the
-- service login like the other two) holds the only grants; the metastore
-- uses it for the platform services alone (platform API, behind the staff
-- checks, and the periodic rollup/fleet/closure pass). An account sees its
-- own usage through system.billing.usage (the system-table export), never
-- through a grant here. The rollup still reads its tenant sources
-- (computes, compute_events, jobs, serving endpoints, database instances)
-- as lake_scheduler, with the grants it already has, and writes the ledger
-- as lake_platform.

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lake_platform') THEN
        CREATE ROLE lake_platform NOLOGIN NOSUPERUSER NOBYPASSRLS;
    END IF;
END
$$;

DO $$
BEGIN
    EXECUTE format('GRANT lake_platform TO %I', current_user);
EXCEPTION WHEN others THEN
    NULL;
END
$$;

CREATE SCHEMA IF NOT EXISTS platform;
REVOKE ALL ON SCHEMA platform FROM PUBLIC;
GRANT USAGE ON SCHEMA platform TO lake_platform;

ALTER TABLE accounts DROP CONSTRAINT IF EXISTS accounts_status_check;
ALTER TABLE accounts ADD CONSTRAINT accounts_status_check
    CHECK (status IN ('trial', 'active', 'suspended', 'closing', 'deleted'));

CREATE TABLE platform.account_closures (
    account_id        uuid PRIMARY KEY REFERENCES accounts (id),
    state             text NOT NULL
                      CHECK (state IN ('requested', 'confirmed', 'withdrawn', 'cancelled', 'deleted')),
    reason            text NOT NULL DEFAULT '',
    requested_by      text NOT NULL,
    requested_at      timestamptz NOT NULL,
    confirmed_by      text,
    confirmed_at      timestamptz,
    export_ends_at    timestamptz,
    deleted_at        timestamptz,
    -- The purge is a stub in this phase: it records that the account's data
    -- would be deleted now and deletes nothing.
    purge_state       text CHECK (purge_state IN ('stub_recorded')),
    updated_at        timestamptz NOT NULL
);

CREATE TABLE platform.usage_records (
    id            uuid PRIMARY KEY,
    seq           bigserial NOT NULL UNIQUE,
    recorded_at   timestamptz NOT NULL DEFAULT now(),
    usage_hour    timestamptz NOT NULL,
    account_id    uuid NOT NULL REFERENCES accounts (id),
    workspace_id  uuid,
    meter         text NOT NULL CHECK (meter IN ('compute', 'sql_warehouse', 'serving', 'oltp',
                      'streaming_ingest', 'ai_tokens', 'serving_endpoint', 'vector_search',
                      'managed_storage', 'egress')),
    unit          text NOT NULL,
    quantity      double precision NOT NULL CHECK (quantity >= 0),
    product       text CHECK (product IN ('lakehouse', 'ai')),
    compute_id    uuid,
    job_id        uuid,
    run_as        text,
    keys          jsonb NOT NULL DEFAULT '{}',
    tags          jsonb NOT NULL DEFAULT '{}',
    source        text NOT NULL CHECK (source IN ('agent', 'query_gateway', 'ai_gateway', 'platform', 'byoc')),
    CHECK (usage_hour = date_trunc('hour', usage_hour))
);
CREATE INDEX usage_records_by_account_hour ON platform.usage_records (account_id, usage_hour);
CREATE INDEX usage_records_by_hour ON platform.usage_records (usage_hour);
CREATE INDEX usage_records_export ON platform.usage_records (account_id, seq);

CREATE TABLE platform.usage_rollups (
    source        text PRIMARY KEY,
    rolled_until  timestamptz NOT NULL,
    updated_at    timestamptz NOT NULL
);

CREATE TABLE platform.platform_audit (
    seq          bigserial PRIMARY KEY,
    id           uuid NOT NULL UNIQUE,
    at           timestamptz NOT NULL,
    actor        text NOT NULL,
    roles        text[] NOT NULL DEFAULT '{}',
    action       text NOT NULL,
    account_id   uuid REFERENCES accounts (id),
    target       text,
    before       jsonb,
    after        jsonb
);
CREATE INDEX platform_audit_by_account ON platform.platform_audit (account_id, seq DESC);

CREATE TABLE platform.support_access (
    id              uuid PRIMARY KEY,
    account_id      uuid NOT NULL REFERENCES accounts (id),
    requested_by    text NOT NULL,
    reason          text NOT NULL,
    duration_hours  integer NOT NULL CHECK (duration_hours BETWEEN 1 AND 72),
    state           text NOT NULL CHECK (state IN ('pending', 'approved', 'denied', 'revoked', 'withdrawn')),
    requested_at    timestamptz NOT NULL,
    decided_by      text,
    decided_at      timestamptz,
    expires_at      timestamptz,
    revoked_by      text,
    revoked_at      timestamptz,
    CHECK ((state = 'approved') <= (expires_at IS NOT NULL))
);
CREATE INDEX support_access_by_account ON platform.support_access (account_id, requested_at DESC);

CREATE TABLE platform.platform_notices (
    id           uuid PRIMARY KEY,
    kind         text NOT NULL CHECK (kind IN ('announcement', 'maintenance', 'incident')),
    title        text NOT NULL,
    body         text NOT NULL DEFAULT '',
    -- Empty: every account.
    account_ids  uuid[] NOT NULL DEFAULT '{}',
    starts_at    timestamptz NOT NULL,
    ends_at      timestamptz,
    created_by   text NOT NULL,
    created_at   timestamptz NOT NULL,
    withdrawn_at timestamptz
);

CREATE TABLE platform.fleet_agents (
    identity        text PRIMARY KEY,
    version         text NOT NULL,
    capabilities    text[] NOT NULL DEFAULT '{}',
    connected_at    timestamptz,
    last_seen_at    timestamptz NOT NULL,
    running_jobs    integer NOT NULL DEFAULT 0
);

CREATE TABLE platform.releases (
    id          uuid PRIMARY KEY,
    version     text NOT NULL,
    channel     text NOT NULL CHECK (channel IN ('stable', 'preview')),
    -- How far it has gone: created, canary (canary accounts), general (everyone).
    ring        text NOT NULL CHECK (ring IN ('created', 'canary', 'general')),
    notes       text NOT NULL DEFAULT '',
    created_by  text NOT NULL,
    created_at  timestamptz NOT NULL,
    updated_at  timestamptz NOT NULL,
    UNIQUE (channel, version)
);

CREATE TABLE platform.account_fleet_settings (
    account_id       uuid PRIMARY KEY REFERENCES accounts (id),
    release_channel  text NOT NULL DEFAULT 'stable' CHECK (release_channel IN ('stable', 'preview')),
    ring             text NOT NULL DEFAULT 'general' CHECK (ring IN ('canary', 'general')),
    -- Weekly window in UTC; NULL day = any day.
    window_day       smallint CHECK (window_day BETWEEN 0 AND 6),
    window_start_hour smallint NOT NULL DEFAULT 2 CHECK (window_start_hour BETWEEN 0 AND 23),
    window_hours     smallint NOT NULL DEFAULT 4 CHECK (window_hours BETWEEN 1 AND 24),
    updated_by       text NOT NULL,
    updated_at       timestamptz NOT NULL
);

CREATE TABLE platform.feature_flags (
    account_id  uuid NOT NULL REFERENCES accounts (id),
    flag        text NOT NULL CHECK (flag ~ '^[a-z][a-z0-9_]{1,62}$'),
    enabled     boolean NOT NULL,
    updated_by  text NOT NULL,
    updated_at  timestamptz NOT NULL,
    PRIMARY KEY (account_id, flag)
);

-- Only lake_platform; nothing to lake_app or lake_scheduler (above).
GRANT SELECT, INSERT, UPDATE ON platform.account_closures, platform.support_access,
    platform.platform_notices, platform.releases, platform.account_fleet_settings,
    platform.feature_flags, platform.fleet_agents, platform.usage_rollups TO lake_platform;
GRANT SELECT, INSERT ON platform.platform_audit, platform.usage_records TO lake_platform;
GRANT USAGE ON SEQUENCE platform.usage_records_seq_seq, platform.platform_audit_seq_seq
    TO lake_platform;
