//! Cron expressions (WorkflowTrigger.cron): 5-field Unix cron (minute hour
//! day-of-month month day-of-week), the Quartz form with seconds (6 fields)
//! and an optional year (7 fields), and the @hourly-style macros. Fields
//! take `*`, `?` (day fields), lists, ranges, steps and JAN-DEC / SUN-SAT;
//! `L` in day-of-month is the month's last day. When both day fields are
//! restricted, a day matching either one matches (Unix rule).
//!
//! Next-fire times are found in the trigger's timezone through ZoneRules:
//! a local time skipped by a DST gap fires at the shifted instant, a local
//! time repeated by a DST fold fires once (its first occurrence).

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};

use lake_kernel::domain::DomainError;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// Local civil time of a timezone (implemented over the tz database by an adapter).
pub trait ZoneRules: Send + Sync {
    /// The local civil time at `at`.
    fn local(&self, at: DateTime<Utc>) -> NaiveDateTime;
    /// The instant of a local civil time: a time in a DST gap moves forward
    /// by the gap, a time in a fold is its earlier occurrence.
    fn instant(&self, local: NaiveDateTime) -> Option<DateTime<Utc>>;
}

/// UTC, for tests and the default timezone.
pub struct UtcZone;

impl ZoneRules for UtcZone {
    fn local(&self, at: DateTime<Utc>) -> NaiveDateTime {
        at.naive_utc()
    }
    fn instant(&self, local: NaiveDateTime) -> Option<DateTime<Utc>> {
        Some(local.and_utc())
    }
}

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];
const DAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
/// How far ahead a schedule is searched before it counts as never firing.
const SEARCH_YEARS: i32 = 5;
const MAX_STEPS: usize = 200_000;

/// A parsed expression; each field is a bit set of the values it allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CronSchedule {
    seconds: u64,
    minutes: u64,
    hours: u64,
    /// Bits 1..=31.
    days_of_month: u64,
    last_day_of_month: bool,
    /// Bits 1..=12.
    months: u64,
    /// Bits 0..=6, Sunday = 0.
    days_of_week: u64,
    dom_restricted: bool,
    dow_restricted: bool,
    /// Inclusive year ranges (Quartz 7th field); None = every year.
    years: Option<Vec<(i32, i32)>>,
}

/// One field's range and spelling.
struct Field {
    name: &'static str,
    min: u32,
    max: u32,
    names: &'static [&'static str],
    /// Value of names[0].
    names_from: u32,
}

const SECOND: Field = Field {
    name: "second",
    min: 0,
    max: 59,
    names: &[],
    names_from: 0,
};
const MINUTE: Field = Field {
    name: "minute",
    min: 0,
    max: 59,
    names: &[],
    names_from: 0,
};
const HOUR: Field = Field {
    name: "hour",
    min: 0,
    max: 23,
    names: &[],
    names_from: 0,
};
const DAY_OF_MONTH: Field = Field {
    name: "day-of-month",
    min: 1,
    max: 31,
    names: &[],
    names_from: 0,
};
const MONTH: Field = Field {
    name: "month",
    min: 1,
    max: 12,
    names: &MONTHS,
    names_from: 1,
};
/// Unix: 0-7, Sunday = 0 or 7.
const UNIX_DOW: Field = Field {
    name: "day-of-week",
    min: 0,
    max: 7,
    names: &DAYS,
    names_from: 0,
};
/// Quartz: 1-7, Sunday = 1.
const QUARTZ_DOW: Field = Field {
    name: "day-of-week",
    min: 1,
    max: 7,
    names: &DAYS,
    names_from: 1,
};

impl Field {
    fn value(&self, raw: &str) -> Result<u32, DomainError> {
        let upper = raw.to_ascii_uppercase();
        if let Some(pos) = self.names.iter().position(|n| *n == upper) {
            return Ok(self.names_from + pos as u32);
        }
        let v: u32 = raw
            .parse()
            .map_err(|_| invalid(format!("cron {}: {raw:?} is not a value", self.name)))?;
        if v < self.min || v > self.max {
            return Err(invalid(format!(
                "cron {}: {v} is outside {}-{}",
                self.name, self.min, self.max
            )));
        }
        Ok(v)
    }

    /// One comma-separated item: `*`, `a`, `a-b`, with an optional `/step`.
    fn item(&self, raw: &str) -> Result<u64, DomainError> {
        let (range, step) = match raw.split_once('/') {
            Some((r, s)) => {
                let step: u32 = s
                    .parse()
                    .ok()
                    .filter(|s| *s > 0)
                    .ok_or_else(|| invalid(format!("cron {}: bad step {s:?}", self.name)))?;
                (r, step)
            }
            None => (raw, 1),
        };
        let (from, to) = match range {
            "*" => (self.min, self.max),
            r => match r.split_once('-') {
                Some((a, b)) => (self.value(a)?, self.value(b)?),
                None if step > 1 => (self.value(r)?, self.max),
                None => {
                    let v = self.value(r)?;
                    (v, v)
                }
            },
        };
        if from > to {
            return Err(invalid(format!(
                "cron {}: range {range:?} runs backwards",
                self.name
            )));
        }
        let mut bits = 0u64;
        let mut v = from;
        while v <= to {
            bits |= 1 << v;
            v += step;
        }
        Ok(bits)
    }

    fn parse(&self, raw: &str) -> Result<u64, DomainError> {
        let mut bits = 0;
        for item in raw.split(',') {
            bits |= self.item(item)?;
        }
        Ok(bits)
    }
}

fn macro_expr(raw: &str) -> Option<&'static str> {
    Some(match raw {
        "@yearly" | "@annually" => "0 0 1 1 *",
        "@monthly" => "0 0 1 * *",
        "@weekly" => "0 0 * * 0",
        "@daily" | "@midnight" => "0 0 * * *",
        "@hourly" => "0 * * * *",
        _ => return None,
    })
}

fn unrestricted(raw: &str) -> bool {
    raw == "*" || raw == "?"
}

fn years(raw: &str) -> Result<Option<Vec<(i32, i32)>>, DomainError> {
    if unrestricted(raw) {
        return Ok(None);
    }
    let year = |s: &str| {
        s.parse::<i32>()
            .ok()
            .filter(|y| (1970..=2199).contains(y))
            .ok_or_else(|| invalid(format!("cron year: {s:?} is not a year")))
    };
    let mut out = Vec::new();
    for item in raw.split(',') {
        let range = match item.split_once('-') {
            Some((a, b)) => (year(a)?, year(b)?),
            None => (year(item)?, year(item)?),
        };
        out.push(range);
    }
    Ok(Some(out))
}

impl CronSchedule {
    pub fn parse(expr: &str) -> Result<Self, DomainError> {
        let expr = expr.trim();
        let expr = macro_expr(expr).unwrap_or(expr);
        let fields: Vec<&str> = expr.split_whitespace().collect();
        let (sec, rest, dow_field) = match fields.len() {
            5 => ("0", &fields[..], &UNIX_DOW),
            6 | 7 => (fields[0], &fields[1..], &QUARTZ_DOW),
            n => {
                return Err(invalid(format!(
                    "a cron expression has 5, 6 or 7 fields, not {n}"
                )));
            }
        };
        let (dom_raw, dow_raw) = (rest[2], rest[4]);
        let last_day_of_month = dom_raw.eq_ignore_ascii_case("L");
        let days_of_month = if unrestricted(dom_raw) || last_day_of_month {
            0
        } else {
            DAY_OF_MONTH.parse(dom_raw)?
        };
        let mut days_of_week = if unrestricted(dow_raw) {
            0
        } else {
            dow_field.parse(dow_raw)?
        };
        if dow_field.min == 1 {
            days_of_week >>= 1; // Quartz 1..=7 -> 0..=6
        } else if days_of_week & (1 << 7) != 0 {
            days_of_week = (days_of_week & !(1 << 7)) | 1; // Unix 7 = Sunday
        }
        Ok(CronSchedule {
            seconds: SECOND.parse(sec)?,
            minutes: MINUTE.parse(rest[0])?,
            hours: HOUR.parse(rest[1])?,
            days_of_month,
            last_day_of_month,
            months: MONTH.parse(rest[3])?,
            days_of_week,
            dom_restricted: !unrestricted(dom_raw),
            dow_restricted: !unrestricted(dow_raw),
            years: rest.get(5).copied().map(years).transpose()?.flatten(),
        })
    }

    fn year_ok(&self, year: i32) -> bool {
        self.years
            .as_ref()
            .is_none_or(|ranges| ranges.iter().any(|(a, b)| (*a..=*b).contains(&year)))
    }

    fn day_ok(&self, date: NaiveDate) -> bool {
        let last = last_day(date);
        let dom = self.days_of_month & (1 << date.day()) != 0
            || (self.last_day_of_month && date.day() == last);
        let dow = self.days_of_week & (1 << date.weekday().num_days_from_sunday()) != 0;
        match (self.dom_restricted, self.dow_restricted) {
            (true, true) => dom || dow,
            (true, false) => dom,
            (false, true) => dow,
            (false, false) => true,
        }
    }

    /// The first fire time strictly after `after`, in `zone`'s local time;
    /// None when nothing matches within five years.
    pub fn next_after(&self, after: DateTime<Utc>, zone: &dyn ZoneRules) -> Option<DateTime<Utc>> {
        let start = zone.local(after).with_nanosecond(0)? + Duration::seconds(1);
        let limit = start.year() + SEARCH_YEARS;
        let mut t = start;
        for _ in 0..MAX_STEPS {
            if t.year() > limit {
                return None;
            }
            match self.advance(t) {
                Some(next) => t = next,
                None => match zone.instant(t) {
                    Some(i) if i > after => return Some(i),
                    _ => t += Duration::seconds(1),
                },
            }
        }
        None
    }

    /// The next local time worth testing when `t` does not match, or None
    /// when it does.
    fn advance(&self, t: NaiveDateTime) -> Option<NaiveDateTime> {
        let date = t.date();
        if !self.year_ok(t.year()) {
            return NaiveDate::from_ymd_opt(t.year() + 1, 1, 1)?.and_hms_opt(0, 0, 0);
        }
        if self.months & (1 << t.month()) == 0 {
            return first_of_next_month(date)?.and_hms_opt(0, 0, 0);
        }
        if !self.day_ok(date) {
            return date.succ_opt()?.and_hms_opt(0, 0, 0);
        }
        if self.hours & (1 << t.hour()) == 0 {
            return Some(t.with_minute(0)?.with_second(0)? + Duration::hours(1));
        }
        if self.minutes & (1 << t.minute()) == 0 {
            return Some(t.with_second(0)? + Duration::minutes(1));
        }
        if self.seconds & (1 << t.second()) == 0 {
            return Some(match next_bit(self.seconds, t.second() + 1) {
                Some(s) => t.with_second(s)?,
                None => t.with_second(0)? + Duration::minutes(1),
            });
        }
        None
    }
}

fn next_bit(bits: u64, from: u32) -> Option<u32> {
    (from..60).find(|b| bits & (1 << b) != 0)
}

fn first_of_next_month(d: NaiveDate) -> Option<NaiveDate> {
    if d.month() == 12 {
        NaiveDate::from_ymd_opt(d.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1)
    }
}

fn last_day(d: NaiveDate) -> u32 {
    first_of_next_month(d)
        .and_then(|n| n.pred_opt())
        .map_or(28, |l| l.day())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn next(expr: &str, after: &str) -> String {
        CronSchedule::parse(expr)
            .unwrap()
            .next_after(at(after), &UtcZone)
            .unwrap()
            .to_rfc3339()
    }

    #[test]
    fn unix_fields() {
        assert_eq!(
            next("0 3 * * *", "2026-12-11T02:59:59Z"),
            "2026-12-11T03:00:00+00:00"
        );
        assert_eq!(
            next("0 3 * * *", "2026-12-11T03:00:00Z"),
            "2026-12-12T03:00:00+00:00"
        );
        assert_eq!(
            next("*/15 * * * *", "2026-12-11T10:07:00Z"),
            "2026-12-11T10:15:00+00:00"
        );
        assert_eq!(
            next("0 9 * * MON-FRI", "2026-12-11T10:00:00Z"),
            "2026-12-14T09:00:00+00:00"
        );
        assert_eq!(
            next("0 0 * * 7", "2026-12-11T10:00:00Z"),
            "2026-12-13T00:00:00+00:00"
        );
        assert_eq!(
            next("@monthly", "2026-12-11T10:00:00Z"),
            "2027-01-01T00:00:00+00:00"
        );
        assert_eq!(
            next("0 0 31 * *", "2027-01-31T00:00:00Z"),
            "2027-03-31T00:00:00+00:00"
        );
    }

    #[test]
    fn quartz_fields() {
        assert_eq!(
            next("30 0 12 ? * WED", "2026-12-11T00:00:00Z"),
            "2026-12-16T12:00:30+00:00"
        );
        assert_eq!(
            next("0 0 0 L * ?", "2027-02-01T00:00:00Z"),
            "2027-02-28T00:00:00+00:00"
        );
        assert_eq!(
            next("0 0 0 1 1 ? 2030", "2026-12-11T00:00:00Z"),
            "2030-01-01T00:00:00+00:00"
        );
        assert_eq!(
            next("0/20 * * * * ?", "2026-12-11T00:00:41Z"),
            "2026-12-11T00:01:00+00:00"
        );
        assert!(
            CronSchedule::parse("0 0 0 1 1 ? 2020")
                .unwrap()
                .next_after(at("2026-01-01T00:00:00Z"), &UtcZone)
                .is_none()
        );
    }

    #[test]
    fn both_day_fields_restricted_match_either() {
        // The 1st or any Monday.
        assert_eq!(
            next("0 0 1 * MON", "2026-12-01T00:00:00Z"),
            "2026-12-07T00:00:00+00:00"
        );
    }

    #[test]
    fn bad_expressions_are_refused() {
        for bad in [
            "* * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "5-1 * * * *",
            "*/0 * * * *",
            "* * * * FOO",
        ] {
            assert!(CronSchedule::parse(bad).is_err(), "{bad}");
        }
    }
}
