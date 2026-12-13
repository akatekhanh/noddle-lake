//! The system tables (business-spec system_catalog.tables): their columns,
//! keys and sources, and the export limits. The catalog's read-only rules
//! live in lake-catalog.

use lake_catalog::domain::system::SYSTEM_CATALOG;

/// Rows recorded within this many seconds wait for the next export run.
pub const EXPORT_LAG_SECS: i64 = 30;
/// At most this many rows per export job.
pub const MAX_EXPORT_ROWS: usize = 1000;
/// A system-table column type (agent.proto SystemColumn.type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnType {
    String,
    Long,
    Int,
    Boolean,
    /// An RFC 3339 string in rows_json.
    Timestamp,
}

impl ColumnType {
    pub fn as_str(self) -> &'static str {
        match self {
            ColumnType::String => "string",
            ColumnType::Long => "long",
            ColumnType::Int => "int",
            ColumnType::Boolean => "boolean",
            ColumnType::Timestamp => "timestamp",
        }
    }
}

/// Which source a system table is exported from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemSource {
    /// Audit events; cursor audit_events.seq.
    Audit,
    /// Jobs; cursor jobs.change_seq.
    JobRuns,
    /// Warehouse statements; cursor query_history.seq. Like
    /// GatewayRequests, the control plane holds only the M1 part: an export
    /// job is the cue (statement ids and workspaces) and the agent writes
    /// the rows, statement text included, from the query gateway's
    /// statement log (M2).
    QueryHistory,
    /// Phase 10: calls of payload-logging serving endpoints; cursor
    /// serving_endpoint_usage.seq. The control plane holds only their ids
    /// (M1): an export job is the data plane's cue and write token, and the
    /// agent writes the rows from the AI gateway's payload log (M2), which
    /// never reaches the control plane.
    GatewayRequests,
    /// Phase 11: the usage ledger (platform_operations.metering); cursor
    /// usage_records.seq. M1 only: meters, quantities and attribution.
    BillingUsage,
    /// ADR-034: the price book versions that rate the account's usage
    /// (lake_billing list_prices); cursor billing_list_prices.seq, which a
    /// changed row takes anew. M1 only: prices, no usage.
    BillingListPrices,
}

/// One system table: `<schema>.<table>` in the system catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemTable {
    pub name: &'static str,
    pub source: SystemSource,
    pub key: &'static [&'static str],
    pub columns: &'static [(&'static str, ColumnType)],
}

use ColumnType::{Boolean, Int, Long, String as Text, Timestamp};

/// business-spec system_catalog.tables[access.audit].
pub const AUDIT: SystemTable = SystemTable {
    name: "access.audit",
    source: SystemSource::Audit,
    key: &["event_id"],
    columns: &[
        ("event_id", Text),
        ("event_time", Timestamp),
        ("account_id", Text),
        ("workspace_id", Text),
        ("principal", Text),
        ("internal", Boolean),
        ("job_id", Text),
        ("source_address", Text),
        ("user_agent", Text),
        ("service", Text),
        ("action", Text),
        ("method", Text),
        ("path", Text),
        ("status_code", Int),
        ("error_code", Text),
        ("request_params", Text),
    ],
};

/// business-spec system_catalog.tables[lakeflow.job_runs].
pub const JOB_RUNS: SystemTable = SystemTable {
    name: "lakeflow.job_runs",
    source: SystemSource::JobRuns,
    key: &["job_id"],
    columns: &[
        ("job_id", Text),
        ("account_id", Text),
        ("workspace_id", Text),
        ("kind", Text),
        ("status", Text),
        ("owner", Text),
        ("run_as", Text),
        ("attempt", Int),
        ("max_attempts", Int),
        ("error", Text),
        ("created_at", Timestamp),
        ("finished_at", Timestamp),
        ("updated_at", Timestamp),
        ("workflow_id", Text),
        ("workflow_run_id", Text),
    ],
};

/// business-spec system_catalog.tables[query.history].
pub const QUERY_HISTORY: SystemTable = SystemTable {
    name: "query.history",
    source: SystemSource::QueryHistory,
    key: &["statement_id"],
    columns: &[
        ("statement_id", Text),
        ("event_time", Timestamp),
        ("account_id", Text),
        ("workspace_id", Text),
        ("compute_id", Text),
        ("principal", Text),
        ("statement_kind", Text),
        ("statement_text", Text),
        ("tables_read", Text),
        ("start_time", Timestamp),
        ("duration_ms", Long),
        ("rows", Long),
        ("bytes", Long),
        ("status", Text),
        ("error_class", Text),
    ],
};

/// business-spec system_catalog.tables[ai.gateway_requests].
pub const GATEWAY_REQUESTS: SystemTable = SystemTable {
    name: "ai.gateway_requests",
    source: SystemSource::GatewayRequests,
    key: &["request_id"],
    columns: &[
        ("request_id", Text),
        ("event_time", Timestamp),
        ("account_id", Text),
        ("workspace_id", Text),
        ("endpoint", Text),
        ("served_entity", Text),
        ("principal", Text),
        ("status_code", Int),
        ("input_tokens", Long),
        ("output_tokens", Long),
        ("latency_ms", Long),
        ("request", Text),
        ("response", Text),
    ],
};

/// system.billing.usage (platform_operations.metering rules): the account's
/// own usage records. The agent's column types have no decimal, so the
/// quantity is in millionths of the meter's unit.
pub const BILLING_USAGE: SystemTable = SystemTable {
    name: "billing.usage",
    source: SystemSource::BillingUsage,
    key: &["record_id"],
    columns: &[
        ("record_id", Text),
        ("account_id", Text),
        ("workspace_id", Text),
        ("usage_hour", Timestamp),
        ("meter", Text),
        ("unit", Text),
        ("usage_quantity_micros", Long),
        ("product", Text),
        ("compute_id", Text),
        ("job_id", Text),
        ("run_as", Text),
        ("usage_keys", Text),
        ("custom_tags", Text),
        ("source", Text),
        ("recorded_at", Timestamp),
    ],
};

/// system.billing.list_prices (platform_operations.metering rules): the
/// price book versions of the account's plans in its mode, every version,
/// one row per price. The unit price is in millionths of the currency unit.
pub const BILLING_LIST_PRICES: SystemTable = SystemTable {
    name: "billing.list_prices",
    source: SystemSource::BillingListPrices,
    key: &["price_id"],
    columns: &[
        ("price_id", Text),
        ("account_id", Text),
        ("price_book_id", Text),
        ("price_book_version", Int),
        ("plan", Text),
        ("deployment_mode", Text),
        ("meter", Text),
        ("unit", Text),
        ("usage_keys", Text),
        ("currency", Text),
        ("unit_price_micros", Long),
        ("effective_from", Timestamp),
        ("effective_until", Timestamp),
    ],
};

/// Every system table, in business-spec order.
pub const SYSTEM_TABLES: [SystemTable; 6] = [
    AUDIT,
    JOB_RUNS,
    QUERY_HISTORY,
    GATEWAY_REQUESTS,
    BILLING_USAGE,
    BILLING_LIST_PRICES,
];

impl SystemTable {
    /// The table named `<schema>.<table>`, if it is a system table.
    pub fn by_name(name: &str) -> Option<SystemTable> {
        SYSTEM_TABLES.into_iter().find(|t| t.name == name)
    }

    /// `system.<schema>.<table>`.
    pub fn full_name(&self) -> String {
        format!("{SYSTEM_CATALOG}.{}", self.name)
    }

    /// The schema the table lives in.
    pub fn schema(&self) -> &'static str {
        self.name.split('.').next().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_named_and_keyed_by_their_columns() {
        for t in SYSTEM_TABLES {
            assert_eq!(SystemTable::by_name(t.name), Some(t));
            for k in t.key {
                assert!(t.columns.iter().any(|(c, _)| c == k), "{}: {k}", t.name);
            }
        }
        assert_eq!(AUDIT.schema(), "access");
        assert_eq!(JOB_RUNS.full_name(), "system.lakeflow.job_runs");
        assert!(SystemTable::by_name("access.secrets").is_none());
        assert_eq!(ColumnType::Long.as_str(), "long");
    }
}
