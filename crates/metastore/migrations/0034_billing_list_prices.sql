-- Metastore schema, version 34 (ADR-034, business-spec system_catalog
-- billing.list_prices): the source of system.billing.list_prices.
--
-- One row per account and price entry of every price book version that
-- rates the account's usage (the books of its plans, in its mode). The
-- billing pass writes it (crates/billing list_prices); a row whose values
-- change - a version's effective_until when the next version is created -
-- takes a new seq, the system-table export cursor, so the export carries
-- it again. Rows are never deleted: past hours stay re-checkable.
--
-- Platform-plane records like the rest of billing (migration 0032):
-- lake_platform only; an account reads its prices through the system
-- table, never through a grant here.

CREATE TABLE platform.billing_list_prices (
    price_id           uuid PRIMARY KEY,
    seq                bigserial NOT NULL UNIQUE,
    recorded_at        timestamptz NOT NULL DEFAULT now(),
    account_id         uuid NOT NULL REFERENCES accounts (id),
    book               text NOT NULL,
    version            integer NOT NULL CHECK (version >= 1),
    plan               text NOT NULL CHECK (plan IN ('trial', 'pay_as_you_go', 'committed', 'enterprise')),
    mode               text NOT NULL CHECK (mode IN ('saas', 'hybrid', 'byoc')),
    meter              text NOT NULL,
    unit               text NOT NULL,
    keys               jsonb NOT NULL DEFAULT '{}',
    currency           text NOT NULL CHECK (currency ~ '^[a-z]{3}$'),
    unit_price_micros  bigint NOT NULL CHECK (unit_price_micros >= 0),
    effective_from     timestamptz NOT NULL,
    effective_until    timestamptz CHECK (effective_until > effective_from)
);
CREATE INDEX billing_list_prices_export ON platform.billing_list_prices (account_id, seq);

GRANT SELECT, INSERT, UPDATE ON platform.billing_list_prices TO lake_platform;
GRANT USAGE ON SEQUENCE platform.billing_list_prices_seq_seq TO lake_platform;

-- A table with account_id after the purge migration (ADR-039); this one is
-- in schema platform, which the purger's cover leaves alone.
SELECT lake_purger_cover();
