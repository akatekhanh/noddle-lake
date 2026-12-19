//! Pure types and rules of the agent: jobs, serving names and types, the
//! lake side of change feeds, system-table batches, backoff, and the hybrid
//! grant and metadata relay rules, vector index syncs, and stream ingest.

pub mod ai;
pub mod backoff;
pub mod csv;
pub mod evaluation;
pub mod feed;
pub mod gateway_log;
pub mod grant;
pub mod job;
pub mod job_statement;
pub mod metadata;
pub mod purge;
pub mod query_history;
pub mod serving;
pub mod serving_orphans;
pub mod stream;
pub mod system;
pub mod vector;
