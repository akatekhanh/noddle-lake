//! TimeZones over the IANA timezone database as jiff finds it on the host
//! (the system zoneinfo). Cron triggers are evaluated in these rules.

use std::sync::Arc;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Timelike, Utc};
use jiff::civil;
use jiff::tz::TimeZone;

use crate::domain::workflow::ZoneRules;
use crate::ports::workflows::TimeZones;
use lake_kernel::domain::DomainError;

/// The host's timezone database.
pub struct SystemTimeZones;

impl TimeZones for SystemTimeZones {
    fn zone(&self, name: &str) -> Result<Arc<dyn ZoneRules>, DomainError> {
        let tz = TimeZone::get(name)
            .map_err(|_| DomainError::Invalid(format!("unknown timezone {name:?}")))?;
        Ok(Arc::new(Zone(tz)))
    }
}

struct Zone(TimeZone);

fn to_civil(local: NaiveDateTime) -> Option<civil::DateTime> {
    civil::DateTime::new(
        i16::try_from(local.year()).ok()?,
        i8::try_from(local.month()).ok()?,
        i8::try_from(local.day()).ok()?,
        i8::try_from(local.hour()).ok()?,
        i8::try_from(local.minute()).ok()?,
        i8::try_from(local.second()).ok()?,
        0,
    )
    .ok()
}

fn from_civil(dt: civil::DateTime) -> Option<NaiveDateTime> {
    let date = NaiveDate::from_ymd_opt(
        i32::from(dt.year()),
        u32::try_from(dt.month()).ok()?,
        u32::try_from(dt.day()).ok()?,
    )?;
    date.and_hms_opt(
        u32::try_from(dt.hour()).ok()?,
        u32::try_from(dt.minute()).ok()?,
        u32::try_from(dt.second()).ok()?,
    )
}

impl ZoneRules for Zone {
    fn local(&self, at: DateTime<Utc>) -> NaiveDateTime {
        jiff::Timestamp::from_second(at.timestamp())
            .ok()
            .and_then(|ts| from_civil(ts.to_zoned(self.0.clone()).datetime()))
            .unwrap_or_else(|| at.naive_utc())
    }

    fn instant(&self, local: NaiveDateTime) -> Option<DateTime<Utc>> {
        let zoned = self
            .0
            .to_ambiguous_zoned(to_civil(local)?)
            .compatible()
            .ok()?;
        DateTime::from_timestamp(zoned.timestamp().as_second(), 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::workflow::CronSchedule;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn next(expr: &str, tz: &str, after: &str) -> String {
        let zone = SystemTimeZones.zone(tz).unwrap();
        CronSchedule::parse(expr)
            .unwrap()
            .next_after(at(after), zone.as_ref())
            .unwrap()
            .to_rfc3339()
    }

    // covers("AC-WF-02")
    #[test]
    fn cron_runs_at_local_time_in_its_timezone() {
        assert_eq!(
            next("0 3 * * *", "Asia/Ho_Chi_Minh", "2026-12-11T00:00:00Z"),
            "2026-12-11T20:00:00+00:00"
        );
        assert_eq!(
            next("0 9 * * *", "America/New_York", "2026-07-01T00:00:00Z"),
            "2026-07-01T13:00:00+00:00"
        );
        assert_eq!(
            next("0 9 * * *", "America/New_York", "2026-12-01T00:00:00Z"),
            "2026-12-01T14:00:00+00:00"
        );
        assert!(SystemTimeZones.zone("Mars/Olympus").is_err());
    }

    #[test]
    fn dst_gaps_shift_and_folds_fire_once() {
        // 2026-03-08 02:30 does not exist in New York: it fires at 03:30 EDT.
        assert_eq!(
            next("30 2 * * *", "America/New_York", "2026-03-08T05:00:00Z"),
            "2026-03-08T07:30:00+00:00"
        );
        // 2026-11-01 01:30 happens twice: only the first (EDT) fires.
        let first = next("30 1 * * *", "America/New_York", "2026-11-01T04:00:00Z");
        assert_eq!(first, "2026-11-01T05:30:00+00:00");
        assert_eq!(
            next("30 1 * * *", "America/New_York", &first),
            "2026-11-02T06:30:00+00:00"
        );
    }
}
