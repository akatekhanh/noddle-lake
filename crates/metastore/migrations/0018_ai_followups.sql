-- Metastore schema, version 18 (phase 10 follow-ups): where a data plane's
-- gateways answer (openapi DataPlane.gateway_url / ai_gateway_url).
--
-- A plane may name the base URLs of its own query gateway and AI gateway;
-- createDataToken hands them out for workspaces on that plane. NULL means
-- the platform default (LAKE_GATEWAY_URL / LAKE_AI_GATEWAY_URL). Existing
-- rows keep NULL. The scheduler policy on vector_indexes (0017) already
-- covers the continuous-sync pass; ai.gateway_requests lives in each
-- workspace's lake, never here.

ALTER TABLE data_planes
    ADD COLUMN gateway_url text
        CHECK (gateway_url IS NULL OR gateway_url ~ '^https?://[^[:space:]]+$'),
    ADD COLUMN ai_gateway_url text
        CHECK (ai_gateway_url IS NULL OR ai_gateway_url ~ '^https?://[^[:space:]]+$');
