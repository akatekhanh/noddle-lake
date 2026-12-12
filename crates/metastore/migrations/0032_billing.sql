-- Metastore schema, version 32 (ADR-034, business-spec platform_operations
-- pricing and billing): the billing stack's own records - crates/billing's
-- store. Platform-plane records, so schema `platform` (ADR-035's default)
-- with grants to lake_platform only; lake_app and lake_scheduler get
-- nothing here. An account reads its billing through the account console's
-- billing operations, which run as lake_platform behind ACCOUNT_ADMIN.
--
-- 1. billing_price_versions: versioned price books. A version is never
--    updated; a price change is a new version from a future hour, so a
--    rated hour keeps its price (AC-BILL-02).
-- 2. billing_plans: each account's plan history (a change takes effect at
--    the next hour).
-- 3. billing_rated_usage: one rated line per usage record (its id), the
--    rating job's cursor in billing_cursors. Lines are rewritten by a
--    re-rating only while no invoice has taken them.
-- 4. billing_invoices and their lines, billing_credit_notes. A finalized
--    invoice is never edited (trigger below): corrections are credit notes.
-- 5. billing_credits (trial, commitment, promotion, credit note) and
--    billing_commitments (prepaid, minimum).
-- 6. billing_budgets: per account, workspace or tag, with thresholds;
--    billing_alerts: what the account console shows, deduplicated.
-- 7. billing_profiles: the customer at the payment provider, the method on
--    file (a provider summary - never a card number), dunning hold, and
--    why billing suspended the account. billing_webhook_events: provider
--    events seen (replays are ignored).
--
-- Usage and invoices outlive a deleted account (the account row stays as
-- its tombstone), so these tables reference accounts like
-- platform.usage_records does.

CREATE TABLE platform.billing_price_versions (
    id              uuid PRIMARY KEY,
    book            text NOT NULL CHECK (book ~ '^[a-z0-9_.-]{2,64}$'),
    plan            text NOT NULL CHECK (plan IN ('trial', 'pay_as_you_go', 'committed', 'enterprise')),
    mode            text NOT NULL CHECK (mode IN ('saas', 'hybrid', 'byoc')),
    version         integer NOT NULL CHECK (version >= 1),
    effective_from  timestamptz NOT NULL,
    currency        text NOT NULL CHECK (currency ~ '^[a-z]{3}$'),
    -- [{meter, keys: {k: v}, unit_price_micros}]
    entries         jsonb NOT NULL,
    -- [{code, description, amount_micros}]
    monthly_fees    jsonb NOT NULL DEFAULT '[]',
    note            text NOT NULL DEFAULT '',
    created_by      text NOT NULL,
    created_at      timestamptz NOT NULL,
    UNIQUE (book, mode, version),
    UNIQUE (book, mode, effective_from)
);

CREATE TABLE platform.billing_plans (
    id              uuid PRIMARY KEY,
    account_id      uuid NOT NULL REFERENCES accounts (id),
    plan            text NOT NULL CHECK (plan IN ('trial', 'pay_as_you_go', 'committed', 'enterprise')),
    book            text NOT NULL,
    effective_from  timestamptz NOT NULL,
    set_by          text NOT NULL,
    set_at          timestamptz NOT NULL
);
CREATE INDEX billing_plans_by_account ON platform.billing_plans (account_id, effective_from);

CREATE TABLE platform.billing_cursors (
    name        text PRIMARY KEY,
    seq         bigint NOT NULL,
    updated_at  timestamptz NOT NULL
);

CREATE TABLE platform.billing_invoices (
    id                   uuid PRIMARY KEY,
    account_id           uuid NOT NULL REFERENCES accounts (id),
    number               text NOT NULL UNIQUE,
    period_start         timestamptz NOT NULL,
    period_end           timestamptz NOT NULL CHECK (period_end > period_start),
    status               text NOT NULL CHECK (status IN ('draft', 'open', 'past_due', 'paid')),
    currency             text NOT NULL CHECK (currency ~ '^[a-z]{3}$'),
    subtotal_micros      bigint NOT NULL,
    credits_micros       bigint NOT NULL CHECK (credits_micros >= 0),
    adjustments_micros   bigint NOT NULL DEFAULT 0,
    total_micros         bigint NOT NULL CHECK (total_micros >= 0),
    credited_micros      bigint NOT NULL DEFAULT 0 CHECK (credited_micros BETWEEN 0 AND total_micros),
    created_at           timestamptz NOT NULL,
    review_ends_at       timestamptz NOT NULL,
    finalized_at         timestamptz,
    due_at               timestamptz,
    paid_at              timestamptz,
    provider_invoice_id  text UNIQUE,
    provider_url         text,
    UNIQUE (account_id, period_start),
    CHECK ((status = 'draft') = (finalized_at IS NULL)),
    CHECK ((status = 'paid') = (paid_at IS NOT NULL))
);
CREATE INDEX billing_invoices_by_status ON platform.billing_invoices (status, period_start DESC);

CREATE TABLE platform.billing_invoice_lines (
    id             uuid PRIMARY KEY,
    invoice_id     uuid NOT NULL REFERENCES platform.billing_invoices (id),
    position       integer NOT NULL,
    kind           text NOT NULL CHECK (kind IN ('usage', 'fee', 'commitment_shortfall', 'credit', 'adjustment')),
    meter          text,
    product        text,
    workspace_id   uuid,
    description    text NOT NULL,
    quantity       double precision NOT NULL DEFAULT 0,
    unit           text,
    amount_micros  bigint NOT NULL,
    credit_id      uuid,
    commitment_id  uuid,
    UNIQUE (invoice_id, position)
);

CREATE TABLE platform.billing_rated_usage (
    usage_record_id    uuid PRIMARY KEY REFERENCES platform.usage_records (id),
    account_id         uuid NOT NULL REFERENCES accounts (id),
    workspace_id       uuid,
    usage_hour         timestamptz NOT NULL,
    meter              text NOT NULL,
    unit               text NOT NULL,
    product            text,
    quantity           double precision NOT NULL,
    plan               text NOT NULL,
    book               text NOT NULL,
    price_version_id   uuid REFERENCES platform.billing_price_versions (id),
    unit_price_micros  bigint NOT NULL CHECK (unit_price_micros >= 0),
    amount_micros      bigint NOT NULL CHECK (amount_micros >= 0),
    currency           text,
    status             text NOT NULL CHECK (status IN ('rated', 'unpriced', 'not_billable')),
    tags               jsonb NOT NULL DEFAULT '{}',
    rated_at           timestamptz NOT NULL,
    invoice_id         uuid REFERENCES platform.billing_invoices (id)
);
CREATE INDEX billing_rated_by_account_hour ON platform.billing_rated_usage (account_id, usage_hour);
CREATE INDEX billing_rated_by_hour ON platform.billing_rated_usage (usage_hour);
CREATE INDEX billing_rated_unbilled ON platform.billing_rated_usage (account_id, usage_hour)
    WHERE invoice_id IS NULL;

CREATE TABLE platform.billing_credits (
    id                uuid PRIMARY KEY,
    account_id        uuid NOT NULL REFERENCES accounts (id),
    kind              text NOT NULL CHECK (kind IN ('trial', 'commitment', 'promotion', 'credit_note')),
    amount_micros     bigint NOT NULL CHECK (amount_micros > 0),
    remaining_micros  bigint NOT NULL CHECK (remaining_micros BETWEEN 0 AND amount_micros),
    starts_at         timestamptz NOT NULL,
    expires_at        timestamptz NOT NULL CHECK (expires_at > starts_at),
    reason            text NOT NULL,
    granted_by        text NOT NULL,
    granted_at        timestamptz NOT NULL,
    commitment_id     uuid
);
CREATE INDEX billing_credits_by_account ON platform.billing_credits (account_id, expires_at);

CREATE TABLE platform.billing_commitments (
    id                  uuid PRIMARY KEY,
    account_id          uuid NOT NULL REFERENCES accounts (id),
    kind                text NOT NULL CHECK (kind IN ('prepaid', 'minimum')),
    amount_micros       bigint NOT NULL CHECK (amount_micros > 0),
    starts_at           timestamptz NOT NULL,
    ends_at             timestamptz NOT NULL CHECK (ends_at > starts_at),
    created_by          text NOT NULL,
    created_at          timestamptz NOT NULL,
    settled_invoice_id  uuid REFERENCES platform.billing_invoices (id)
);

CREATE TABLE platform.billing_credit_notes (
    id                 uuid PRIMARY KEY,
    invoice_id         uuid NOT NULL REFERENCES platform.billing_invoices (id),
    account_id         uuid NOT NULL REFERENCES accounts (id),
    number             text NOT NULL UNIQUE,
    amount_micros      bigint NOT NULL CHECK (amount_micros > 0),
    reason             text NOT NULL,
    created_by         text NOT NULL,
    created_at         timestamptz NOT NULL,
    provider_ref       text,
    account_credit_id  uuid REFERENCES platform.billing_credits (id)
);

CREATE TABLE platform.billing_budgets (
    id              uuid PRIMARY KEY,
    account_id      uuid NOT NULL REFERENCES accounts (id),
    name            text NOT NULL,
    scope_kind      text NOT NULL CHECK (scope_kind IN ('account', 'workspace', 'tag')),
    scope_value     text,
    amount_micros   bigint NOT NULL CHECK (amount_micros > 0),
    thresholds      integer[] NOT NULL,
    hard_cap        boolean NOT NULL DEFAULT false,
    revision        integer NOT NULL,
    capped_cycle    timestamptz,
    created_by      text NOT NULL,
    created_at      timestamptz NOT NULL,
    updated_at      timestamptz NOT NULL,
    CHECK ((scope_kind = 'account') = (scope_value IS NULL))
);
CREATE INDEX billing_budgets_by_account ON platform.billing_budgets (account_id);

CREATE TABLE platform.billing_alerts (
    id          uuid PRIMARY KEY,
    account_id  uuid NOT NULL REFERENCES accounts (id),
    kind        text NOT NULL CHECK (kind IN ('budget', 'dunning', 'trial', 'payment')),
    severity    text NOT NULL CHECK (severity IN ('info', 'warning', 'critical')),
    message     text NOT NULL,
    dedupe_key  text NOT NULL UNIQUE,
    created_at  timestamptz NOT NULL
);
CREATE INDEX billing_alerts_by_account ON platform.billing_alerts (account_id, created_at DESC);

CREATE TABLE platform.billing_profiles (
    account_id           uuid PRIMARY KEY REFERENCES accounts (id),
    provider             text,
    customer_ref         text,
    payment_method       text,
    payment_method_at    timestamptz,
    dunning_hold_until   timestamptz,
    dunning_hold_reason  text,
    suspended_for        text CHECK (suspended_for IN ('billing', 'trial_ended')),
    updated_at           timestamptz NOT NULL,
    UNIQUE (provider, customer_ref)
);

CREATE TABLE platform.billing_webhook_events (
    provider     text NOT NULL,
    event_id     text NOT NULL,
    kind         text NOT NULL,
    received_at  timestamptz NOT NULL,
    PRIMARY KEY (provider, event_id)
);

-- A finalized invoice is never edited: once it leaves draft, its amounts,
-- period, number and currency are frozen and its lines can no longer
-- change; only status, credited amount, dates and provider fields move.
CREATE FUNCTION platform.billing_invoice_frozen() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.status <> 'draft' AND (
        NEW.subtotal_micros, NEW.credits_micros, NEW.adjustments_micros, NEW.total_micros,
        NEW.period_start, NEW.period_end, NEW.number, NEW.currency, NEW.account_id
    ) IS DISTINCT FROM (
        OLD.subtotal_micros, OLD.credits_micros, OLD.adjustments_micros, OLD.total_micros,
        OLD.period_start, OLD.period_end, OLD.number, OLD.currency, OLD.account_id
    ) THEN
        RAISE EXCEPTION 'invoice % is finalized: corrections are credit notes', OLD.number;
    END IF;
    IF OLD.status <> 'draft' AND NEW.status = 'draft' THEN
        RAISE EXCEPTION 'invoice % is finalized and cannot return to draft', OLD.number;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER billing_invoice_frozen BEFORE UPDATE ON platform.billing_invoices
    FOR EACH ROW EXECUTE FUNCTION platform.billing_invoice_frozen();

CREATE FUNCTION platform.billing_lines_frozen() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    target uuid := CASE WHEN TG_OP = 'DELETE' THEN OLD.invoice_id ELSE NEW.invoice_id END;
BEGIN
    IF EXISTS (SELECT 1 FROM platform.billing_invoices WHERE id = target AND status <> 'draft') THEN
        RAISE EXCEPTION 'the lines of a finalized invoice never change';
    END IF;
    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END
$$;
CREATE TRIGGER billing_lines_frozen BEFORE INSERT OR UPDATE OR DELETE ON platform.billing_invoice_lines
    FOR EACH ROW EXECUTE FUNCTION platform.billing_lines_frozen();

-- Only lake_platform; nothing to lake_app or lake_scheduler.
GRANT SELECT, INSERT ON platform.billing_price_versions, platform.billing_plans,
    platform.billing_invoice_lines, platform.billing_alerts, platform.billing_webhook_events
    TO lake_platform;
GRANT SELECT, INSERT, UPDATE ON platform.billing_cursors, platform.billing_invoices,
    platform.billing_rated_usage, platform.billing_credits, platform.billing_commitments,
    platform.billing_credit_notes, platform.billing_profiles TO lake_platform;
GRANT SELECT, INSERT, UPDATE, DELETE ON platform.billing_budgets TO lake_platform;
