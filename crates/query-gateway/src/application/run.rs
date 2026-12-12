//! A statement's background run: wait for its warehouse to be running (the
//! control plane started it when it was stopped), run it on the engine as the
//! caller, then record the outcome once - in memory, in the data plane's
//! statement log (M2) and, as its M1 part, in the control plane's history.

use super::query::{NO_SELECT, UNAVAILABLE_MESSAGE};
use super::statements::Inner;
use crate::domain::engine_text::scrub;
use crate::domain::profile;
use crate::domain::statements::{Failure, StatementRecord};
use crate::ports::warehouse::{EngineFailure, EngineOutput, EngineRun, WarehouseSession};
use std::sync::{Arc, PoisonError};
use std::time::Duration;
use uuid::Uuid;

/// How long a statement waits for its warehouse to start.
pub const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);
/// How often it asks again meanwhile.
const STARTUP_POLL: Duration = Duration::from_secs(1);

pub(super) struct Runner {
    inner: Arc<Inner>,
}

/// The failure a statement records for an engine error (openapi
/// executeStatement): a refusal the catalog made while the statement ran
/// records only the business-spec copy (copy.permission_denied_select) -
/// the engine's text names internal URLs - and a statement's own mistake
/// keeps its explanation without internal addresses. The engine's text goes
/// to the log.
pub(super) fn failure(id: Uuid, e: EngineFailure) -> Failure {
    match e {
        EngineFailure::PermissionDenied(detail) => refused(id, &detail),
        EngineFailure::Query(detail) => mistake(id, &detail),
        EngineFailure::Cancelled => Failure::new("CANCELLED", "cancelled"),
        EngineFailure::Unavailable(m) => unavailable(&m),
    }
}

/// A grant or policy refusal: the copy only, the engine's text to the log.
fn refused(id: Uuid, detail: &str) -> Failure {
    tracing::info!(statement = %id, %detail, "statement refused by the catalog");
    Failure::new("PERMISSION_DENIED", NO_SELECT)
}

/// The statement's own mistake, without internal addresses.
fn mistake(id: Uuid, detail: &str) -> Failure {
    tracing::debug!(statement = %id, %detail, "statement failed");
    Failure::new("INVALID_PARAMETER_VALUE", scrub(detail))
}

/// A dependency outage: the detail goes to the log, the statement records
/// only TEMPORARILY_UNAVAILABLE.
fn unavailable(detail: &str) -> Failure {
    tracing::warn!(%detail, "statement failed: dependency unavailable");
    Failure::new("TEMPORARILY_UNAVAILABLE", UNAVAILABLE_MESSAGE)
}

impl Runner {
    pub fn new(inner: Arc<Inner>) -> Self {
        Self { inner }
    }

    fn now(&self) -> i64 {
        (self.inner.deps.clock)()
    }

    fn cancel_of(&self, id: Uuid) -> Option<crate::ports::warehouse::Cancel> {
        let entries = self
            .inner
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries.get(&id).map(|e| e.cancel.clone())
    }

    /// Run the statement to its end; every exit records an outcome.
    pub async fn drive(
        self,
        id: Uuid,
        token: String,
        session: WarehouseSession,
        mut run: EngineRun,
    ) {
        let Some(cancel) = self.cancel_of(id) else {
            return;
        };
        let session = match self
            .wait_for_warehouse((id, &token), session, &cancel)
            .await
        {
            Ok(s) => s,
            Err(f) => {
                let now = self.now();
                self.finish(id, |r| {
                    r.fail(f, None, now);
                    true
                })
                .await;
                return;
            }
        };
        if !self.update(id, StatementRecord::run) {
            return;
        }
        self.report_id(id);
        run.catalog_token = session.catalog_token;
        run.threads = session.warehouse.threads;
        run.memory_gb = session.warehouse.memory_gb;
        let result = self.inner.deps.engine.run(run, cancel).await;
        self.complete(id, result).await;
    }

    async fn wait_for_warehouse(
        &self,
        (id, token): (Uuid, &str),
        mut session: WarehouseSession,
        cancel: &crate::ports::warehouse::Cancel,
    ) -> Result<WarehouseSession, Failure> {
        let started = tokio::time::Instant::now();
        while session.warehouse.state != "running" {
            if cancel.is_cancelled() {
                return Err(Failure::new("CANCELLED", "cancelled"));
            }
            if started.elapsed() >= STARTUP_TIMEOUT {
                return Err(Failure::new(
                    "INTERNAL_ERROR",
                    format!(
                        "the warehouse {} did not start within {} seconds",
                        session.warehouse.name,
                        STARTUP_TIMEOUT.as_secs()
                    ),
                ));
            }
            tokio::time::sleep(STARTUP_POLL).await;
            session = self
                .inner
                .deps
                .control
                .warehouse_session(token, session.warehouse.id, id)
                .await
                .map_err(|e| unavailable(&e.to_string()))?;
        }
        Ok(session)
    }

    async fn complete(&self, id: Uuid, result: Result<EngineOutput, EngineFailure>) {
        let now = self.now();
        match result {
            Ok(out) => {
                let profile = out.profile.as_ref().map(profile::map);
                self.finish(id, |r| {
                    r.succeed(out.rows, profile, now);
                    true
                })
                .await;
            }
            Err(EngineFailure::Cancelled) => self.finish(id, |r| r.cancel(now)).await,
            Err(e) => {
                let f = failure(id, e);
                self.finish(id, |r| {
                    r.fail(f, None, now);
                    true
                })
                .await;
            }
        }
    }

    /// Change a record in memory; false when it is gone or `change` declined.
    fn update(&self, id: Uuid, change: impl FnOnce(&mut StatementRecord) -> bool) -> bool {
        let mut entries = self
            .inner
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries.get_mut(&id).is_some_and(|e| change(&mut e.record))
    }

    /// Move a statement to a terminal state once: the first caller logs it
    /// (without its rows), reports it and wakes whoever waits; later calls
    /// change nothing.
    pub async fn finish(&self, id: Uuid, change: impl FnOnce(&mut StatementRecord) -> bool) {
        let finished = {
            let mut entries = self
                .inner
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(entry) = entries.get_mut(&id) else {
                return;
            };
            if entry.record.status.is_terminal() || !change(&mut entry.record) {
                return;
            }
            if !entry.record.status.is_terminal() {
                return;
            }
            entry.cancel.cancel();
            let _ = entry.done.send(true);
            let mut logged = entry.record.clone();
            logged.result = None;
            logged
        };
        if let Err(e) = self.inner.deps.log.append(&finished).await {
            tracing::warn!(statement = %id, "statement log append failed: {e}");
        }
        self.report(&finished);
    }

    fn report_id(&self, id: Uuid) {
        let record = {
            let entries = self
                .inner
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            entries.get(&id).map(|e| e.record.clone())
        };
        if let Some(r) = record {
            self.report(&r);
        }
    }

    /// Send the M1 entry to the control plane in the background.
    pub fn report(&self, record: &StatementRecord) {
        let entry = record.history_entry();
        let control = self.inner.deps.control.clone();
        tokio::spawn(async move {
            if let Err(e) = control.report_history(std::slice::from_ref(&entry)).await {
                tracing::warn!(statement = %entry.statement_id, "query history report failed: {e}");
            }
        });
    }
}
