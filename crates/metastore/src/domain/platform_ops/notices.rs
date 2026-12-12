//! Notices (platform_operations.notices): maintenance, incident and
//! announcement banners, to every account or chosen ones, shown in the
//! account and workspace consoles while in force.

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{bounded_text, invalid};
use lake_kernel::domain::DomainError;

/// Most accounts one notice may name (an empty list means every account).
pub const MAX_NOTICE_ACCOUNTS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Announcement,
    Maintenance,
    Incident,
}

impl NoticeKind {
    pub const ALL: [NoticeKind; 3] = [
        NoticeKind::Announcement,
        NoticeKind::Maintenance,
        NoticeKind::Incident,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            NoticeKind::Announcement => "announcement",
            NoticeKind::Maintenance => "maintenance",
            NoticeKind::Incident => "incident",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        NoticeKind::ALL
            .into_iter()
            .find(|k| k.as_str() == raw)
            .ok_or_else(|| invalid(format!("{raw:?} is not a notice kind")))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: Uuid,
    pub kind: NoticeKind,
    pub title: String,
    pub body: String,
    /// Empty: every account.
    pub account_ids: Vec<Uuid>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub created_by: String,
    pub created_at: DateTime<Utc>,
    pub withdrawn_at: Option<DateTime<Utc>>,
}

/// A notice as a staff member writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoticeDraft {
    pub kind: String,
    pub title: String,
    pub body: String,
    pub account_ids: Vec<Uuid>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
}

impl Notice {
    pub fn publish(
        id: Uuid,
        draft: &NoticeDraft,
        by: &str,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let starts_at = draft.starts_at.unwrap_or(now);
        if draft.ends_at.is_some_and(|e| e <= starts_at) {
            return Err(invalid("ends_at must be after starts_at"));
        }
        if draft.account_ids.len() > MAX_NOTICE_ACCOUNTS {
            return Err(invalid(format!(
                "a notice names at most {MAX_NOTICE_ACCOUNTS} accounts"
            )));
        }
        let mut account_ids = draft.account_ids.clone();
        account_ids.sort();
        account_ids.dedup();
        Ok(Notice {
            id,
            kind: NoticeKind::parse(&draft.kind)?,
            title: bounded_text("title", &draft.title, 1, 120)?,
            body: bounded_text("body", &draft.body, 0, 2000)?,
            account_ids,
            starts_at,
            ends_at: draft.ends_at,
            created_by: by.to_string(),
            created_at: now,
            withdrawn_at: None,
        })
    }

    /// scheduled, active, ended or withdrawn.
    pub fn state(&self, now: DateTime<Utc>) -> &'static str {
        if self.withdrawn_at.is_some() {
            "withdrawn"
        } else if now < self.starts_at {
            "scheduled"
        } else if self.ends_at.is_some_and(|e| e <= now) {
            "ended"
        } else {
            "active"
        }
    }

    /// Whether the account's consoles show it now.
    pub fn shown_to(&self, account: Uuid, now: DateTime<Utc>) -> bool {
        self.state(now) == "active"
            && (self.account_ids.is_empty() || self.account_ids.contains(&account))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn notices_show_to_their_accounts_while_in_force() {
        let now = DateTime::from_timestamp(1_765_000_000, 0).unwrap();
        let a = Uuid::from_u128(1);
        let draft = NoticeDraft {
            kind: "maintenance".into(),
            title: "Upgrade".into(),
            account_ids: vec![a],
            ends_at: Some(now + Duration::hours(1)),
            ..NoticeDraft::default()
        };
        let mut n = Notice::publish(a, &draft, "root", now).unwrap();
        assert!(n.shown_to(a, now));
        assert!(!n.shown_to(Uuid::from_u128(2), now));
        assert!(!n.shown_to(a, now + Duration::hours(1)));
        n.withdrawn_at = Some(now);
        assert_eq!(n.state(now), "withdrawn");
        let bad = NoticeDraft {
            kind: "party".into(),
            title: "x".into(),
            ..NoticeDraft::default()
        };
        assert!(Notice::publish(a, &bad, "root", now).is_err());
    }
}
