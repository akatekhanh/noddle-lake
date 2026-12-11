//! e2e crash simulation (LAKE_AGENT_TEST_FAULT). Production never sets it.

use crate::ports::FaultHook;

/// `exit_after_lake_commit`: the process dies the way a SIGKILL would leave
/// things - lake committed, slot not advanced, no result sent.
pub struct ExitAfterLakeCommit;

impl FaultHook for ExitAfterLakeCommit {
    fn after_lake_commit(&self) {
        tracing::warn!("test fault: exiting between the lake commit and the slot advance");
        std::process::exit(86);
    }
}
