-- Phase 9 compute follow-up: the account's running-worker quota is part of
-- its record (business-spec tenancy.quotas max_running_workers, default 64).

ALTER TABLE accounts
    ADD COLUMN IF NOT EXISTS max_running_workers integer NOT NULL DEFAULT 64
        CHECK (max_running_workers >= 0);
