-- Metastore schema, version 35: job kind workspace_purge (ADR-039,
-- agent.proto WorkspacePurge). The account purge's DataPlane step queues
-- one per workspace, run as the reserved principal system by an agent of
-- the workspace's data plane: it deletes the workspace's managed prefixes
-- (hybrid) and drops its serving database.

ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check
    CHECK (kind IN ('ingest', 'transform', 'quality_scan', 'sync', 'export', 'sql', 'serve_copy',
                    'sync_table', 'change_feed', 'oltp_provision', 'system_export', 'vector_sync',
                    'stream_ingest', 'workspace_purge'));
