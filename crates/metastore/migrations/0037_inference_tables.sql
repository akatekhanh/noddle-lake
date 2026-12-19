-- Metastore schema, version 37 (phase 13): the inference tables of a
-- serving endpoint (business-spec ai.ai_gateway).
--
-- An endpoint with an inference table enabled has two catalog tables,
-- <prefix>_payload and <prefix>_traces, owned by its creator. The AI
-- gateway writes their rows in the data plane; the control plane keeps only
-- the references (M1), cleared when a table is dropped. The tables outlive
-- the endpoint and a disabled configuration.

ALTER TABLE serving_endpoints
    ADD COLUMN payload_table_id uuid REFERENCES tables (id) ON DELETE SET NULL,
    ADD COLUMN traces_table_id uuid REFERENCES tables (id) ON DELETE SET NULL;
