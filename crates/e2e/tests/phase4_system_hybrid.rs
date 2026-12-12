//! Phase-4 exit criterion AC-SYS-01 in hybrid (contracts/architecture.yaml
//! #rollout.phase_4): the metastore holds no storage setting, so the
//! system_export jobs commit through the agent's catalog proxy like any
//! other job, and the grantee reads the system tables through SQL jobs.
//! The scenario is the saas one (harness::system::export_round_trip).

use lake_e2e::harness::metastore::{use_hybrid, use_system_export};
use lake_e2e::harness::{Stack, exclusive, system};

fn hybrid_system_stack() -> anyhow::Result<Stack> {
    use_hybrid()?;
    use_system_export()?;
    Stack::up()
}

// covers("AC-SYS-01")
#[tokio::test]
async fn hybrid_events_and_finished_jobs_reach_the_system_tables_and_a_replay_changes_nothing() {
    let _serial = exclusive().await;
    let stack = hybrid_system_stack().unwrap();
    system::export_round_trip(&stack).await.unwrap();
}
