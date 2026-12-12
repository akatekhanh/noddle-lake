-- Metastore schema, version 19 (phase 10 follow-ups): the cue for
-- ai.gateway_requests (business-spec system_catalog). The data plane writes
-- the rows from its AI gateway payload log into the workspace's own lake;
-- the control plane only queues the export (a system_export run as system,
-- whose rows are call ids and workspace ids) and never holds a payload.
--
-- Each usage row (M1) gets an export cursor; the scheduler reads the ids of
-- calls to payload-logging endpoints, never a payload (there is none here).
ALTER TABLE serving_endpoint_usage ADD COLUMN seq bigserial;
CREATE INDEX serving_endpoint_usage_by_seq ON serving_endpoint_usage (account_id, seq);
GRANT USAGE ON SEQUENCE serving_endpoint_usage_seq_seq TO lake_app;

CREATE POLICY scheduler ON serving_endpoint_usage TO lake_scheduler USING (true);
CREATE POLICY scheduler ON serving_endpoints TO lake_scheduler USING (true);
GRANT SELECT ON serving_endpoint_usage, serving_endpoints TO lake_scheduler;
