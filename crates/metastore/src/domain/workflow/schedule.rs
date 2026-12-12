//! A workflow's trigger state, kept in the scheduler's one schedule store
//! (P-SOT-01): the next cron fire time, or the snapshots a table_update
//! trigger last saw.
//!
//! Missed cron slots (scheduler down, workflow paused) fire once: the store
//! keeps the first missed time, and firing moves it to the next slot after
//! now, never to the next slot after the missed one.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::settings::TriggerKind;

/// A snapshot id for a watched table that has none (or does not exist yet).
pub const NO_SNAPSHOT: i64 = -1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub workflow_id: Uuid,
    /// Cron or TableUpdate; manual workflows have no schedule.
    pub kind: TriggerKind,
    /// Cron: the next slot to fire (in the past when slots were missed).
    pub next_fire_at: Option<DateTime<Utc>>,
    pub last_fired_at: Option<DateTime<Utc>>,
    /// TableUpdate: catalog.schema.table -> last seen snapshot id.
    pub watched: BTreeMap<String, i64>,
    /// TableUpdate: a new snapshot was seen and its run waits for min_interval.
    pub pending_since: Option<DateTime<Utc>>,
}

impl Schedule {
    /// A cron schedule armed at `next`.
    pub fn cron(workflow_id: Uuid, next: Option<DateTime<Utc>>) -> Self {
        Schedule {
            workflow_id,
            kind: TriggerKind::Cron,
            next_fire_at: next,
            last_fired_at: None,
            watched: BTreeMap::new(),
            pending_since: None,
        }
    }

    /// A table_update schedule whose baseline is the snapshots seen now.
    pub fn tables(workflow_id: Uuid, baseline: BTreeMap<String, i64>) -> Self {
        Schedule {
            workflow_id,
            kind: TriggerKind::TableUpdate,
            next_fire_at: None,
            last_fired_at: None,
            watched: baseline,
            pending_since: None,
        }
    }

    /// Cron: whether a slot is due.
    pub fn cron_due(&self, now: DateTime<Utc>) -> bool {
        self.kind == TriggerKind::Cron && self.next_fire_at.is_some_and(|t| t <= now)
    }

    /// Cron: record a firing at `now`; `next` is the first slot after now,
    /// so every missed slot is covered by this one run.
    pub fn fired(&mut self, now: DateTime<Utc>, next: Option<DateTime<Utc>>) {
        self.last_fired_at = Some(now);
        self.next_fire_at = next;
    }

    /// TableUpdate: take the snapshots seen now and say whether a run is
    /// due. A changed snapshot marks the trigger pending; a pending trigger
    /// fires once min_interval has passed since its last run, so commits in
    /// between are covered by one run.
    pub fn observe_tables(
        &mut self,
        seen: BTreeMap<String, i64>,
        min_interval_secs: i64,
        now: DateTime<Utc>,
    ) -> bool {
        let changed = seen
            .iter()
            .any(|(table, snap)| match self.watched.get(table) {
                Some(old) => old != snap,
                None => *snap != NO_SNAPSHOT,
            });
        if changed && self.pending_since.is_none() {
            self.pending_since = Some(now);
        }
        self.watched = seen;
        if self.pending_since.is_none() {
            return false;
        }
        let rested = self
            .last_fired_at
            .is_none_or(|last| now - last >= Duration::seconds(min_interval_secs.max(0)));
        if rested {
            self.pending_since = None;
            self.last_fired_at = Some(now);
        }
        rested
    }
}

#[cfg(test)]
mod tests {
    use super::super::cron::{CronSchedule, UtcZone};
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    // covers("AC-WF-02")
    #[test]
    fn missed_cron_slots_fire_once() {
        let cron = CronSchedule::parse("0 * * * *").unwrap();
        let armed = cron.next_after(at("2026-12-11T00:30:00Z"), &UtcZone);
        let mut s = Schedule::cron(Uuid::nil(), armed);
        assert!(!s.cron_due(at("2026-12-11T00:59:59Z")));
        // The scheduler was down across three slots (01:00, 02:00, 03:00).
        let now = at("2026-12-11T03:20:00Z");
        let mut runs = 0;
        while s.cron_due(now) {
            runs += 1;
            s.fired(now, cron.next_after(now, &UtcZone));
        }
        assert_eq!(runs, 1);
        assert_eq!(s.next_fire_at, Some(at("2026-12-11T04:00:00Z")));
    }

    #[test]
    fn table_updates_fire_at_most_once_per_interval() {
        let base = BTreeMap::from([("c.s.t".to_string(), 1), ("c.s.u".to_string(), NO_SNAPSHOT)]);
        let mut s = Schedule::tables(Uuid::nil(), base.clone());
        let t0 = at("2026-12-11T00:00:00Z");
        assert!(!s.observe_tables(base.clone(), 60, t0), "nothing changed");
        let one = BTreeMap::from([("c.s.t".to_string(), 2), ("c.s.u".to_string(), NO_SNAPSHOT)]);
        assert!(
            s.observe_tables(one.clone(), 60, t0),
            "a new snapshot fires"
        );
        let two = BTreeMap::from([("c.s.t".to_string(), 3), ("c.s.u".to_string(), NO_SNAPSHOT)]);
        assert!(
            !s.observe_tables(two.clone(), 60, t0 + Duration::seconds(10)),
            "inside min_interval"
        );
        assert!(
            !s.observe_tables(two.clone(), 60, t0 + Duration::seconds(30)),
            "still pending"
        );
        assert!(
            s.observe_tables(two.clone(), 60, t0 + Duration::seconds(61)),
            "fires once after the interval"
        );
        assert!(!s.observe_tables(two, 60, t0 + Duration::seconds(200)));
        let created = BTreeMap::from([("c.s.t".to_string(), 3), ("c.s.u".to_string(), 7)]);
        assert!(
            s.observe_tables(created, 60, t0 + Duration::seconds(300)),
            "a table's first snapshot counts"
        );
    }
}
