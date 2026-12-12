//! Fleet (platform_operations.fleet): releases by channel and ring, each
//! account's ring and maintenance window, feature flags per account, and
//! the agents' last reported status. Records only in this phase: nothing
//! is rolled out by them yet.

use chrono::{DateTime, Datelike, Timelike, Utc};
use uuid::Uuid;

use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseTrack {
    Stable,
    Preview,
}

impl ReleaseTrack {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseTrack::Stable => "stable",
            ReleaseTrack::Preview => "preview",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "stable" => Ok(ReleaseTrack::Stable),
            "preview" => Ok(ReleaseTrack::Preview),
            _ => Err(invalid(format!(
                "channel must be stable or preview (got {raw:?})"
            ))),
        }
    }
}

/// How far a release has gone: canary accounts first, then everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReleaseRing {
    Created,
    Canary,
    General,
}

impl ReleaseRing {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseRing::Created => "created",
            ReleaseRing::Canary => "canary",
            ReleaseRing::General => "general",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "created" => Ok(ReleaseRing::Created),
            "canary" => Ok(ReleaseRing::Canary),
            "general" => Ok(ReleaseRing::General),
            _ => Err(invalid(format!(
                "ring must be created, canary or general (got {raw:?})"
            ))),
        }
    }
}

/// An account's ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountRing {
    Canary,
    General,
}

impl AccountRing {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountRing::Canary => "canary",
            AccountRing::General => "general",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        match raw {
            "canary" => Ok(AccountRing::Canary),
            "general" => Ok(AccountRing::General),
            _ => Err(invalid(format!(
                "an account's ring is canary or general (got {raw:?})"
            ))),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub id: Uuid,
    pub version: String,
    pub channel: ReleaseTrack,
    pub ring: ReleaseRing,
    pub notes: String,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A version label: 1-64 of letters, digits, `.`, `-`, `+`, `_`.
pub fn check_version(raw: &str) -> Result<String, DomainError> {
    let v = raw.trim();
    let ok = !v.is_empty()
        && v.len() <= 64
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'));
    if ok {
        Ok(v.to_string())
    } else {
        Err(invalid(format!("{raw:?} is not a version label")))
    }
}

impl Release {
    pub fn create(
        id: Uuid,
        (version, channel, notes): (&str, &str, &str),
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        Ok(Release {
            id,
            version: check_version(version)?,
            channel: ReleaseTrack::parse(channel)?,
            ring: ReleaseRing::Created,
            notes: bounded_text("notes", notes, 0, 2000)?,
            created_by: by.to_string(),
            created_at: now,
            updated_at: now,
        })
    }

    /// One ring forward at a time: created, canary, general (AC-PLAT-03).
    pub fn promote(&mut self, to: ReleaseRing, now: DateTime<Utc>) -> Result<(), DomainError> {
        let next = match self.ring {
            ReleaseRing::Created => ReleaseRing::Canary,
            ReleaseRing::Canary => ReleaseRing::General,
            ReleaseRing::General => {
                return Err(invalid("the release has reached every account already"));
            }
        };
        if to != next {
            return Err(invalid(format!(
                "a {} release moves to {} next, never straight to {}",
                self.ring.as_str(),
                next.as_str(),
                to.as_str()
            )));
        }
        self.ring = to;
        self.updated_at = now;
        Ok(())
    }

    /// Whether an account in `ring` on `channel` takes this release.
    pub fn reaches(&self, channel: ReleaseTrack, ring: AccountRing) -> bool {
        self.channel == channel
            && match self.ring {
                ReleaseRing::Created => false,
                ReleaseRing::Canary => ring == AccountRing::Canary,
                ReleaseRing::General => true,
            }
    }
}

/// A weekly maintenance window in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaintenanceWindow {
    /// 0 = Monday .. 6 = Sunday; None = every day.
    pub day: Option<u8>,
    pub start_hour: u8,
    pub hours: u8,
}

impl Default for MaintenanceWindow {
    fn default() -> Self {
        MaintenanceWindow {
            day: None,
            start_hour: 2,
            hours: 4,
        }
    }
}

impl MaintenanceWindow {
    pub fn checked(self) -> Result<Self, DomainError> {
        if self.day.is_some_and(|d| d > 6)
            || self.start_hour > 23
            || !(1..=24).contains(&self.hours)
        {
            return Err(invalid(
                "a maintenance window is day 0-6 (or every day), start_hour 0-23 and 1-24 hours",
            ));
        }
        Ok(self)
    }

    /// Whether `t` falls inside the window.
    pub fn contains(&self, t: DateTime<Utc>) -> bool {
        let week_hour = |day: u32, hour: u32| day * 24 + hour;
        let now = week_hour(t.weekday().num_days_from_monday(), t.hour());
        let days: Vec<u32> = match self.day {
            Some(d) => vec![u32::from(d)],
            None => (0..7).collect(),
        };
        days.into_iter().any(|d| {
            let start = week_hour(d, u32::from(self.start_hour));
            let end = start + u32::from(self.hours);
            (start..end).contains(&now) || (start..end).contains(&(now + 7 * 24))
        })
    }
}

/// An account's release settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetSettings {
    pub account_id: Uuid,
    pub channel: ReleaseTrack,
    pub ring: AccountRing,
    pub window: MaintenanceWindow,
    pub updated_by: String,
    pub updated_at: DateTime<Utc>,
}

impl FleetSettings {
    pub fn default_for(account_id: Uuid, now: DateTime<Utc>) -> Self {
        FleetSettings {
            account_id,
            channel: ReleaseTrack::Stable,
            ring: AccountRing::General,
            window: MaintenanceWindow::default(),
            updated_by: String::new(),
            updated_at: now,
        }
    }

    /// The newest release this account takes (releases newest first).
    pub fn target<'a>(&self, releases: &'a [Release]) -> Option<&'a Release> {
        releases.iter().find(|r| r.reaches(self.channel, self.ring))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureFlag {
    pub account_id: Uuid,
    pub flag: String,
    pub enabled: bool,
    pub updated_by: String,
    pub updated_at: DateTime<Utc>,
}

/// A flag name: a lowercase letter, then 1-62 of lowercase, digits, `_`.
pub fn check_flag(raw: &str) -> Result<String, DomainError> {
    let ok = raw.len() >= 2
        && raw.len() <= 63
        && raw.starts_with(|c: char| c.is_ascii_lowercase())
        && raw
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(raw.to_string())
    } else {
        Err(invalid(format!("{raw:?} is not a feature flag name")))
    }
}

/// An agent's last known status (snapshotted from the agent stream).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentStatus {
    pub identity: String,
    pub version: String,
    pub capabilities: Vec<String>,
    pub connected_at: Option<DateTime<Utc>>,
    pub last_seen_at: DateTime<Utc>,
    pub running_jobs: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        // 2025-12-06 05:46:40 UTC, a Saturday.
        DateTime::from_timestamp(1_765_000_000, 0).unwrap()
    }

    #[test]
    fn releases_reach_canary_accounts_first() {
        let mut r = Release::create(Uuid::nil(), ("1.2.0", "stable", ""), "root", now()).unwrap();
        assert!(!r.reaches(ReleaseTrack::Stable, AccountRing::Canary));
        assert!(r.promote(ReleaseRing::General, now()).is_err());
        r.promote(ReleaseRing::Canary, now()).unwrap();
        assert!(r.reaches(ReleaseTrack::Stable, AccountRing::Canary));
        assert!(!r.reaches(ReleaseTrack::Stable, AccountRing::General));
        r.promote(ReleaseRing::General, now()).unwrap();
        assert!(r.reaches(ReleaseTrack::Stable, AccountRing::General));
        assert!(!r.reaches(ReleaseTrack::Preview, AccountRing::General));
    }

    #[test]
    fn windows_wrap_the_week() {
        let w = MaintenanceWindow {
            day: Some(5),
            start_hour: 4,
            hours: 4,
        };
        assert!(w.checked().unwrap().contains(now()));
        let sunday_late = MaintenanceWindow {
            day: Some(6),
            start_hour: 22,
            hours: 4,
        };
        let monday_1am = DateTime::from_timestamp(1_765_155_600, 0).unwrap();
        assert!(sunday_late.contains(monday_1am));
        assert!(MaintenanceWindow { day: Some(7), ..w }.checked().is_err());
        assert!(check_flag("preview_sql").is_ok() && check_flag("Bad").is_err());
    }
}
