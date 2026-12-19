//! Wire forms of what a session sends: job specs, claim results, and the
//! job kinds an agent's Hello capabilities open.

use super::super::proto::{self, ClaimResult};
use crate::application::ai::sync::VectorSyncSpec;
use crate::application::scheduler::{Claim, JobSpec};
use crate::application::stream::StreamIngestSpec;
use crate::domain::JobKind;
use crate::ports::purge::WorkspacePurge;

/// Field for field; absent embedding fields are proto defaults (empty, 0).
fn vector_sync(v: VectorSyncSpec) -> proto::VectorSyncSpec {
    proto::VectorSyncSpec {
        index_id: v.index_id.to_string(),
        source_catalog: v.source_catalog,
        source_table: v.source_table,
        snapshot_id: v.snapshot_id,
        primary_key: v.primary_key,
        source_column: v.source_column,
        index_catalog: v.index_catalog,
        index_table: v.index_table,
        embedding_endpoint: v.embedding_endpoint.unwrap_or_default(),
        embedding_dimension: v.embedding_dimension.unwrap_or(0),
        data_token: v.data_token.unwrap_or_default(),
    }
}

/// The connection's non-secret options plus its id (agent.proto field 8),
/// which names the connection's namespace in the data plane's secret store.
/// The id also rides along as option `connection_id` for agents built
/// before field 8 (KAFKA options never use that name).
fn stream_ingest(s: StreamIngestSpec) -> proto::StreamIngestSpec {
    let connection_id = s.connection_id.to_string();
    let mut options = s.options;
    options.insert("connection_id".into(), connection_id.clone());
    proto::StreamIngestSpec {
        connection_id,
        connection: s.connection,
        options: options.into_iter().collect(),
        topics: s.topics,
        target_table: s.target_table,
        format: s.format,
        starting_offsets: s.starting_offsets,
        max_records: s.max_records,
    }
}

fn workspace_purge(w: WorkspacePurge) -> proto::WorkspacePurge {
    proto::WorkspacePurge {
        account_id: w.account_id.to_string(),
        workspace_id: w.workspace_id.to_string(),
        storage_prefixes: w.storage_prefixes,
        serving: w.serving,
    }
}

fn to_proto(spec: JobSpec) -> proto::JobSpec {
    proto::JobSpec {
        kind: spec.wire_kind().to_string(),
        run_as: spec.run_as,
        workspace_id: spec.workspace_id.to_string(),
        catalog: spec.catalog,
        sql: spec.sql,
        serve_copy: spec.serve_copy.map(|c| proto::ServeCopy {
            mart_id: c.mart_id,
            source_table: c.source_table,
            snapshot_id: c.snapshot_id,
            target_table: c.target_table,
        }),
        catalog_token: spec.catalog_token,
        sync_table: spec.sync_table.map(|t| proto::SyncTable {
            synced_table_id: t.synced_table_id,
            source_table: t.source_table,
            snapshot_id: t.snapshot_id,
            database: t.database,
            target_table: t.target_table,
            drop: t.drop,
        }),
        change_feed: spec.change_feed.map(|f| proto::ChangeFeed {
            change_feed_id: f.change_feed_id,
            database: f.database,
            source_table: f.source_table,
            target_table: f.target_table,
            slot_name: f.slot_name,
            drop: f.drop,
            backfill: f.backfill,
        }),
        oltp_provision: spec.oltp_provision.map(|p| proto::OltpProvision {
            database: p.database,
            drop: p.drop,
            backup_id: p.backup_id.map(|b| b.to_string()).unwrap_or_default(),
        }),
        system_export: spec.system_export.map(|e| proto::SystemExport {
            table: e.table,
            columns: e
                .columns
                .into_iter()
                .map(|(name, r#type)| proto::SystemColumn { name, r#type })
                .collect(),
            key_columns: e.key_columns,
            rows_json: e.rows_json,
        }),
        // Absent = a job queued before phase 6: today's limits.
        compute: spec.compute.map(|c| proto::ComputeSpec {
            compute_id: c.compute_id.to_string(),
            engine: c.engine.as_str().to_string(),
            size: c.size.as_str().to_string(),
            threads: c.size.threads(),
            memory_gb: c.size.memory_gb(),
        }),
        vector_sync: spec.vector_sync.map(vector_sync),
        stream_ingest: spec.stream_ingest.map(stream_ingest),
        workspace_purge: spec.workspace_purge.map(workspace_purge),
        ai: spec.ai.map(|a| proto::AiAccess {
            data_token: a.data_token,
            defaults_json: a.defaults_json,
        }),
    }
}

/// agent.proto AiUsage as the scheduler keeps it (counts only).
pub(super) fn ai_usage(u: proto::AiUsage) -> crate::domain::job_ai::AiUsage {
    crate::domain::job_ai::AiUsage {
        rows: u.rows,
        failed_rows: u.failed_rows,
        calls: u.calls,
        tokens: u.tokens,
    }
}

/// Kinds an agent with these Hello capabilities can run (agent.proto names
/// engines, e.g. "duckdb", or job kinds). None listed means every agent kind
/// but system_export, vector_sync, stream_ingest and workspace_purge, which
/// only an agent listing them is offered (an agent built before phase 10
/// cannot run vector_sync, one before ADR-031 cannot run stream_ingest, one
/// before ADR-039 cannot run workspace_purge).
pub(super) fn kinds_for(capabilities: &[String]) -> Vec<JobKind> {
    if capabilities.is_empty() {
        return JobKind::AGENT_KINDS
            .into_iter()
            .filter(|k| {
                !matches!(
                    k,
                    JobKind::SystemExport
                        | JobKind::VectorSync
                        | JobKind::StreamIngest
                        | JobKind::WorkspacePurge
                        | JobKind::Evaluation
                )
            })
            .collect();
    }
    let has = |names: &[&str]| capabilities.iter().any(|c| names.contains(&c.as_str()));
    let mut kinds = Vec::new();
    if has(&["duckdb", "sql"]) {
        kinds.push(JobKind::Sql);
    }
    if has(&["serve_copy"]) {
        kinds.push(JobKind::ServeCopy);
    }
    for kind in [
        JobKind::SyncTable,
        JobKind::ChangeFeed,
        JobKind::OltpProvision,
        JobKind::SystemExport,
        JobKind::VectorSync,
        JobKind::StreamIngest,
        JobKind::WorkspacePurge,
        JobKind::Evaluation,
    ] {
        if has(&[kind.as_str()]) {
            kinds.push(kind);
        }
    }
    kinds
}

pub(super) fn claim_result(job_id: String, claim: Claim) -> ClaimResult {
    ClaimResult {
        job_id,
        granted: claim.granted,
        attempt: u32::try_from(claim.attempt).unwrap_or(0),
        lease_expires_at_unix_ms: claim.lease_expires_at.map_or(0, |t| t.timestamp_millis()),
        spec: claim.spec.map(to_proto),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_map_to_agent_kinds() {
        assert_eq!(kinds_for(&[]).len(), JobKind::AGENT_KINDS.len() - 5);
        assert!(!kinds_for(&[]).contains(&JobKind::Evaluation));
        assert!(!kinds_for(&[]).contains(&JobKind::StreamIngest));
        assert!(!kinds_for(&[]).contains(&JobKind::WorkspacePurge));
        assert_eq!(
            kinds_for(&["duckdb".into(), "workspace_purge".into()]),
            vec![JobKind::Sql, JobKind::WorkspacePurge]
        );
        assert_eq!(
            kinds_for(&["stream_ingest".into()]),
            vec![JobKind::StreamIngest]
        );
        assert!(!kinds_for(&[]).contains(&JobKind::SystemExport));
        assert_eq!(
            kinds_for(&["system_export".into()]),
            vec![JobKind::SystemExport]
        );
        assert_eq!(kinds_for(&["duckdb".into()]), vec![JobKind::Sql]);
        assert_eq!(kinds_for(&["serve_copy".into()]), vec![JobKind::ServeCopy]);
        assert!(kinds_for(&["spark".into()]).is_empty());
    }
}
