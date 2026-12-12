-- Metastore schema, version 25: job kind stream_ingest (ADR-031,
-- business-spec streaming). A user kind: a stream_ingest job appends
-- Kafka-protocol topics to a bronze table through a KAFKA connection.
-- Connection types live in the objects' JSON spec, so KAFKA needs no change.

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export', 'sql', 'serve_copy',
                    'sync_table', 'change_feed', 'oltp_provision', 'system_export', 'vector_sync',
                    'stream_ingest'));
