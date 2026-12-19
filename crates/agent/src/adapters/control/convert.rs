//! Generated proto messages <-> the application's protocol types.

use super::proto::{self, agent_message::Body as Up, control_message::Body as Down};
use crate::application::protocol::{Inbound, Outbound};
use crate::domain::ai::AiAccess;
use crate::domain::job::{
    CatalogToken, ChangeFeed, ClaimedJob, ComputeSpec, JobKind, JobSpec, OltpProvision, ServeCopy,
    SyncTable, SystemColumn, SystemExport,
};
use crate::domain::purge::WorkspacePurgeSpec;
use crate::domain::stream::StreamIngest;
use crate::domain::vector::{DataToken, VectorSync};

/// agent.proto AiUsage: counts only.
fn ai_usage(u: crate::domain::ai::AiUsage) -> proto::AiUsage {
    proto::AiUsage {
        rows: u.rows,
        failed_rows: u.failed_rows,
        calls: u.calls,
        tokens: u.tokens,
    }
}

pub fn outbound(message: Outbound) -> proto::AgentMessage {
    let body = match message {
        Outbound::Hello {
            agent_version,
            capabilities,
            free_slots,
        } => Up::Hello(proto::Hello {
            agent_version,
            capabilities: capabilities
                .iter()
                .map(|k| k.as_str().to_string())
                .collect(),
            free_slots,
        }),
        Outbound::Heartbeat {
            running_job_ids,
            free_slots,
        } => Up::Heartbeat(proto::Heartbeat {
            running_job_ids,
            free_slots,
        }),
        Outbound::Claim { job_id } => Up::Claim(proto::ClaimJob { job_id }),
        Outbound::Progress {
            job_id,
            attempt,
            message,
            fraction,
            ai,
        } => Up::Progress(proto::JobProgress {
            job_id,
            message,
            fraction,
            attempt,
            ai: ai.map(ai_usage),
        }),
        Outbound::Complete {
            job_id,
            attempt,
            result_json,
        } => Up::Complete(proto::CompleteJob {
            job_id,
            result_json,
            attempt,
        }),
        Outbound::Fail {
            job_id,
            attempt,
            error,
            retryable,
        } => Up::Fail(proto::FailJob {
            job_id,
            error,
            retryable,
            attempt,
        }),
    };
    proto::AgentMessage { body: Some(body) }
}

/// None for an empty message or a claim result carrying an unusable spec.
pub fn inbound(message: proto::ControlMessage) -> Option<Inbound> {
    let inbound = match message.body? {
        Down::Welcome(w) => Inbound::Welcome {
            agent_id: w.agent_id,
            heartbeat_seconds: w.heartbeat_seconds,
            lease_seconds: w.lease_seconds,
        },
        // This agent runs DuckDB workers only: offers of another engine's
        // compute are for an agent with that runtime (agent.proto JobOffer).
        Down::Offer(o) if !o.engine.is_empty() && o.engine != "duckdb" => return None,
        Down::Offer(o) => Inbound::Offer {
            job_id: o.job_id,
            kind: o.kind,
        },
        Down::ClaimResult(r) => claim_result(r),
        Down::Cancel(c) => Inbound::Cancel { job_id: c.job_id },
        Down::LeaseRenewed(l) => Inbound::LeaseRenewed { job_ids: l.job_ids },
        // The runtime hands relay requests to `relay` before they get here.
        Down::WriteMetadata(_) | Down::ReadMetadata(_) => return None,
    };
    Some(inbound)
}

fn claim_result(r: proto::ClaimResult) -> Inbound {
    let job = r.spec.filter(|_| r.granted).and_then(|spec| {
        Some(Box::new(ClaimedJob {
            job_id: r.job_id.clone(),
            attempt: r.attempt,
            spec: job_spec(spec)?,
        }))
    });
    Inbound::ClaimResult {
        job_id: r.job_id,
        // A granted claim whose spec this agent cannot run is treated as lost;
        // its lease expires and another agent may take it.
        granted: r.granted && job.is_some(),
        job,
    }
}

fn job_spec(spec: proto::JobSpec) -> Option<JobSpec> {
    let workspace_purge = match spec.workspace_purge {
        Some(p) => Some(workspace_purge(p)?),
        None => None,
    };
    Some(JobSpec {
        kind: JobKind::parse(&spec.kind)?,
        run_as: spec.run_as,
        workspace_id: spec.workspace_id,
        catalog: spec.catalog,
        sql: spec.sql,
        serve_copy: spec.serve_copy.map(|c| ServeCopy {
            mart_id: c.mart_id,
            source_table: c.source_table,
            snapshot_id: c.snapshot_id,
            target_table: c.target_table,
        }),
        catalog_token: CatalogToken::new(spec.catalog_token),
        sync_table: spec.sync_table.map(|s| SyncTable {
            synced_table_id: s.synced_table_id,
            source_table: s.source_table,
            snapshot_id: s.snapshot_id,
            database: s.database,
            target_table: s.target_table,
            drop: s.drop,
        }),
        change_feed: spec.change_feed.map(|c| ChangeFeed {
            change_feed_id: c.change_feed_id,
            database: c.database,
            source_table: c.source_table,
            target_table: c.target_table,
            slot_name: c.slot_name,
            drop: c.drop,
            backfill: c.backfill,
        }),
        oltp_provision: spec.oltp_provision.map(|p| OltpProvision {
            database: p.database,
            drop: p.drop,
            backup_id: p.backup_id,
        }),
        system_export: spec.system_export.map(system_export),
        compute: spec.compute.map(|c| ComputeSpec {
            compute_id: c.compute_id,
            engine: c.engine,
            size: c.size,
            threads: c.threads,
            memory_gb: c.memory_gb,
        }),
        vector_sync: spec.vector_sync.map(vector_sync),
        stream_ingest: spec.stream_ingest.map(stream_ingest),
        workspace_purge,
        ai: spec
            .ai
            .map(|a| AiAccess::new(a.data_token, a.defaults_json)),
    })
}

/// Field for field; None when an id is not a UUID (the control plane never
/// sends one). The executor checks the prefixes (`domain::purge::plan`).
fn workspace_purge(p: proto::WorkspacePurge) -> Option<WorkspacePurgeSpec> {
    Some(WorkspacePurgeSpec {
        account_id: uuid::Uuid::parse_str(&p.account_id).ok()?,
        workspace_id: uuid::Uuid::parse_str(&p.workspace_id).ok()?,
        storage_prefixes: p.storage_prefixes,
        serving: p.serving,
    })
}

/// Field for field, with proto defaults (empty, 0) as absent and table
/// names qualified by their catalog; the executor validates it
/// (`VectorSync::validated`) so a bad spec fails the job.
fn vector_sync(v: proto::VectorSyncSpec) -> VectorSync {
    let qualify = |catalog: &str, table: String| {
        if table.split('.').count() == 2 {
            format!("{catalog}.{table}")
        } else {
            table
        }
    };
    let text = |s: String| (!s.is_empty()).then_some(s);
    VectorSync {
        index_id: v.index_id,
        source_table: qualify(&v.source_catalog, v.source_table),
        source_catalog: v.source_catalog,
        snapshot_id: v.snapshot_id,
        primary_key: v.primary_key,
        source_column: v.source_column,
        index_table: qualify(&v.index_catalog, v.index_table),
        index_catalog: v.index_catalog,
        embedding_endpoint: text(v.embedding_endpoint),
        embedding_dimension: (v.embedding_dimension > 0).then_some(v.embedding_dimension),
        data_token: text(v.data_token).map(DataToken::new),
    }
}

/// Field for field; the executor validates it (`StreamIngest::checked`)
/// so a bad spec fails the job instead of losing the claim.
fn stream_ingest(s: proto::StreamIngestSpec) -> StreamIngest {
    StreamIngest {
        connection: s.connection,
        options: s.options.into_iter().collect(),
        topics: s.topics,
        target_table: s.target_table,
        format: s.format,
        starting_offsets: s.starting_offsets,
        max_records: s.max_records,
    }
}

/// Field for field; the executor validates it (`SystemBatch::parse`) so a
/// bad batch fails the job instead of losing the claim.
fn system_export(e: proto::SystemExport) -> SystemExport {
    SystemExport {
        table: e.table,
        columns: e
            .columns
            .into_iter()
            .map(|c| SystemColumn {
                name: c.name,
                column_type: c.r#type,
            })
            .collect(),
        key_columns: e.key_columns,
        rows_json: e.rows_json,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_purge_spec_comes_through_and_a_bad_id_loses_the_claim() {
        let purge = |account: &str| proto::JobSpec {
            kind: "workspace_purge".into(),
            run_as: "system".into(),
            workspace_id: "00000000-0000-0000-0000-000000000002".into(),
            workspace_purge: Some(proto::WorkspacePurge {
                account_id: account.into(),
                workspace_id: "00000000-0000-0000-0000-000000000002".into(),
                storage_prefixes: vec!["s3://b/accounts/a/".into()],
                serving: true,
            }),
            ..Default::default()
        };
        let spec = job_spec(purge("00000000-0000-0000-0000-000000000001")).unwrap();
        assert_eq!(spec.kind, JobKind::WorkspacePurge);
        let p = spec.workspace_purge.unwrap();
        assert_eq!(p.account_id, uuid::Uuid::from_u128(1));
        assert_eq!(p.storage_prefixes, vec!["s3://b/accounts/a/".to_string()]);
        assert!(p.serving);
        assert!(job_spec(purge("not-a-uuid")).is_none());
    }

    #[test]
    fn ai_access_comes_in_and_ai_counts_go_out() {
        let sql = proto::JobSpec {
            kind: "sql".into(),
            ai: Some(proto::AiAccess {
                data_token: "tok".into(),
                defaults_json: r#"{"chat_endpoint":"chat"}"#.into(),
            }),
            ..Default::default()
        };
        let ai = job_spec(sql).unwrap().ai.unwrap();
        assert_eq!(ai.expose_token(), "tok");
        assert!(ai.defaults_json.contains("chat"));
        let usage = crate::domain::ai::AiUsage {
            rows: 3,
            failed_rows: 1,
            calls: 2,
            tokens: 9,
        };
        let progress = Outbound::Progress {
            job_id: "j".into(),
            attempt: 1,
            message: "ai".into(),
            fraction: -1.0,
            ai: Some(usage),
        };
        let Some(Up::Progress(p)) = outbound(progress).body else {
            panic!("progress");
        };
        let ai = p.ai.unwrap();
        assert_eq!((ai.rows, ai.failed_rows, ai.calls, ai.tokens), (3, 1, 2, 9));
    }

    #[test]
    fn every_report_puts_the_attempt_on_the_wire() {
        let reports = [
            Outbound::Progress {
                job_id: "j".into(),
                attempt: 4,
                message: "m".into(),
                fraction: 0.5,
                ai: None,
            },
            Outbound::Complete {
                job_id: "j".into(),
                attempt: 4,
                result_json: "{}".into(),
            },
            Outbound::Fail {
                job_id: "j".into(),
                attempt: 4,
                error: "e".into(),
                retryable: false,
            },
        ];
        for report in reports {
            let attempt = match outbound(report).body {
                Some(Up::Progress(p)) => p.attempt,
                Some(Up::Complete(c)) => c.attempt,
                Some(Up::Fail(f)) => f.attempt,
                other => panic!("unexpected {other:?}"),
            };
            assert_eq!(attempt, 4);
        }
    }
}
