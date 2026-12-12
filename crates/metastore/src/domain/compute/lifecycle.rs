//! The compute state machine the scheduler drives (business-spec
//! compute.rules): a compute starts on its first job, runs at most
//! max_workers jobs at once, and stops after auto_stop_minutes idle. An
//! attached compute's state follows its principal's calls.
//!
//! On a single-host data plane a managed DuckDB compute has nothing to boot -
//! each job gets its own worker process - so `starting` lasts one scheduler
//! tick; the state still records when the compute was asked to run.

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{ComputeSize, ComputeSpec, ComputeState, Engine, RunMode};

/// An attached compute whose principal made no call for this long is shown stopped.
pub const ATTACHED_IDLE_MINUTES: i64 = 10;

/// One compute as the scheduler sees it, with its live job counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetEntry {
    pub id: Uuid,
    pub account_id: Uuid,
    pub workspace_id: Uuid,
    pub engine: Engine,
    pub run_mode: RunMode,
    pub state: ComputeState,
    pub auto_stop_minutes: i32,
    pub running: i64,
    pub pending: i64,
    /// The later of the last state change and the last change of any of
    /// its jobs: auto-stop counts idle time from here.
    pub idle_since: DateTime<Utc>,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
}

/// A state change the scheduler applies, with the timeline message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub to: ComputeState,
    pub message: String,
}

fn to(state: ComputeState, message: impl Into<String>) -> Option<Transition> {
    Some(Transition {
        to: state,
        message: message.into(),
    })
}

/// The next state of `e` at `now`, if any; `enabled` is the account's
/// engine gate for its engine.
pub fn next(e: &FleetEntry, now: DateTime<Utc>, enabled: bool) -> Option<Transition> {
    match e.run_mode {
        RunMode::Managed => next_managed(e, now, enabled),
        RunMode::Attached => next_attached(e, now, enabled),
    }
}

fn next_managed(e: &FleetEntry, now: DateTime<Utc>, enabled: bool) -> Option<Transition> {
    match e.state {
        ComputeState::Starting | ComputeState::Running if !enabled => to(
            ComputeState::Stopping,
            format!("the {} add-on was disabled", e.engine.as_str()),
        ),
        ComputeState::Starting => to(ComputeState::Running, "workers ready"),
        ComputeState::Stopping if e.running == 0 => to(ComputeState::Stopped, "stopped"),
        ComputeState::Running if is_idle(e, now) => to(
            ComputeState::Stopping,
            format!("idle for {} minutes", e.auto_stop_minutes),
        ),
        _ => None,
    }
}

/// No job running or waiting, and auto-stop (non-zero) has elapsed.
fn is_idle(e: &FleetEntry, now: DateTime<Utc>) -> bool {
    e.auto_stop_minutes > 0
        && e.running == 0
        && e.pending == 0
        && now - e.idle_since >= Duration::minutes(i64::from(e.auto_stop_minutes))
}

fn next_attached(e: &FleetEntry, now: DateTime<Utc>, enabled: bool) -> Option<Transition> {
    if e.state != ComputeState::Running {
        return None;
    }
    if !enabled {
        return to(
            ComputeState::Stopped,
            format!("the {} add-on was disabled", e.engine.as_str()),
        );
    }
    let quiet = e
        .last_heartbeat_at
        .is_none_or(|t| now - t >= Duration::minutes(ATTACHED_IDLE_MINUTES));
    if quiet {
        return to(ComputeState::Stopped, "no calls from the engine");
    }
    None
}

/// A stopped (or failed) compute starts when a job is queued on it.
pub fn starts_on_job(state: ComputeState) -> bool {
    matches!(state, ComputeState::Stopped | ComputeState::Error)
}

/// The compute row a claim locks, with its running job count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputeAdmission {
    pub compute_id: Uuid,
    pub engine: Engine,
    pub run_mode: RunMode,
    pub state: ComputeState,
    pub size: Option<ComputeSize>,
    pub max_workers: i32,
    /// Jobs of the compute running now (the claimed one not included).
    pub running: i64,
}

/// Whether one more job may start on the compute (at most max_workers at
/// once, only while running), and the spec its worker gets.
pub fn admit(a: &ComputeAdmission) -> Result<ComputeSpec, &'static str> {
    if a.run_mode != RunMode::Managed {
        return Err("an attached compute runs no platform jobs");
    }
    if a.state != ComputeState::Running {
        return Err("the compute is not running");
    }
    if a.running >= i64::from(a.max_workers) {
        return Err("the compute runs max_workers jobs already");
    }
    let size = a.size.ok_or("a managed compute has a size")?;
    Ok(ComputeSpec {
        compute_id: a.compute_id,
        engine: a.engine,
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(state: ComputeState) -> FleetEntry {
        FleetEntry {
            id: Uuid::nil(),
            account_id: Uuid::nil(),
            workspace_id: Uuid::nil(),
            engine: Engine::Duckdb,
            run_mode: RunMode::Managed,
            state,
            auto_stop_minutes: 30,
            running: 0,
            pending: 0,
            idle_since: Utc::now(),
            last_heartbeat_at: None,
        }
    }

    // covers("AC-COMP-01")
    #[test]
    fn a_compute_stops_after_auto_stop_minutes_idle() {
        let now = Utc::now();
        let mut e = entry(ComputeState::Running);
        e.idle_since = now - Duration::minutes(29);
        assert_eq!(next(&e, now, true), None);
        e.idle_since = now - Duration::minutes(30);
        assert_eq!(next(&e, now, true).unwrap().to, ComputeState::Stopping);
        e.pending = 1;
        assert_eq!(next(&e, now, true), None, "queued work keeps it up");
        e.pending = 0;
        e.auto_stop_minutes = 0;
        assert_eq!(next(&e, now, true), None, "0 = never");
        let mut stopping = entry(ComputeState::Stopping);
        stopping.running = 1;
        assert_eq!(next(&stopping, now, true), None, "waits for running jobs");
        stopping.running = 0;
        assert_eq!(
            next(&stopping, now, true).unwrap().to,
            ComputeState::Stopped
        );
    }

    // covers("AC-COMP-01")
    #[test]
    fn a_compute_starts_on_the_next_job() {
        assert!(starts_on_job(ComputeState::Stopped));
        assert!(starts_on_job(ComputeState::Error));
        assert!(!starts_on_job(ComputeState::Stopping));
        let e = entry(ComputeState::Starting);
        assert_eq!(
            next(&e, Utc::now(), true).unwrap().to,
            ComputeState::Running
        );
    }

    // covers("AC-COMP-01")
    #[test]
    fn at_most_max_workers_jobs_run_at_once() {
        let mut a = ComputeAdmission {
            compute_id: Uuid::nil(),
            engine: Engine::Duckdb,
            run_mode: RunMode::Managed,
            state: ComputeState::Running,
            size: Some(ComputeSize::Small),
            max_workers: 2,
            running: 1,
        };
        let spec = admit(&a).unwrap();
        assert_eq!((spec.size.threads(), spec.size.memory_gb()), (8, 16));
        a.running = 2;
        assert!(admit(&a).is_err());
        a.running = 0;
        a.state = ComputeState::Starting;
        assert!(
            admit(&a).is_err(),
            "a job waiting for a starting compute stays pending"
        );
        a.state = ComputeState::Running;
        a.run_mode = RunMode::Attached;
        assert!(admit(&a).is_err());
    }

    // covers("AC-COMP-04")
    #[test]
    fn disabling_an_add_on_stops_its_computes() {
        let now = Utc::now();
        let mut attached = entry(ComputeState::Running);
        attached.engine = Engine::Spark;
        attached.run_mode = RunMode::Attached;
        attached.last_heartbeat_at = Some(now);
        assert_eq!(next(&attached, now, true), None);
        assert_eq!(
            next(&attached, now, false).unwrap().to,
            ComputeState::Stopped
        );
        attached.last_heartbeat_at = Some(now - Duration::minutes(ATTACHED_IDLE_MINUTES));
        assert_eq!(
            next(&attached, now, true).unwrap().to,
            ComputeState::Stopped
        );
        let managed = entry(ComputeState::Running);
        assert_eq!(
            next(&managed, now, false).unwrap().to,
            ComputeState::Stopping
        );
    }
}
