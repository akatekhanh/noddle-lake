//! Wire shapes of the phase 11 operations (.local/tasks/pl1-openapi-draft.yaml
//! until the architect merges it into contracts/openapi.yaml). Times are
//! epoch milliseconds, as in the rest of the platform API.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::application::platform::support::SupportView;
use crate::application::platform::usage::UsageQuery;
use crate::domain::platform_ops::lifecycle::Closure;
use crate::domain::platform_ops::notices::{Notice, NoticeDraft};
use crate::domain::platform_ops::staff::StaffAction;
use crate::domain::platform_ops::support::SupportAccess;
use crate::domain::platform_ops::usage::{UsageFilter, UsageRow};
use crate::domain::{Job, Workspace};

use super::super::platform::dto::AccountDto;

pub(super) fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

fn opt_ms(t: Option<DateTime<Utc>>) -> Option<i64> {
    t.map(ms)
}

/// getPlatformUsage / getAccountUsage query.
#[derive(Deserialize, Default)]
pub struct UsageQueryDto {
    pub start_time: Option<i64>,
    pub end_time: Option<i64>,
    pub group_by: Option<String>,
    pub account_id: Option<String>,
    pub workspace_id: Option<String>,
    pub meter: Option<String>,
}

impl From<UsageQueryDto> for UsageQuery {
    fn from(q: UsageQueryDto) -> Self {
        UsageQuery {
            start_time: q.start_time,
            end_time: q.end_time,
            group_by: q.group_by,
            account_id: q.account_id,
            workspace_id: q.workspace_id,
            meter: q.meter,
        }
    }
}

#[derive(Serialize)]
pub struct UsageRowDto {
    pub day: Option<i64>,
    pub account_id: Option<String>,
    pub workspace_id: Option<String>,
    pub meter: &'static str,
    pub unit: &'static str,
    pub product: Option<String>,
    pub compute_id: Option<String>,
    pub quantity: f64,
    pub records: i64,
}

impl From<UsageRow> for UsageRowDto {
    fn from(r: UsageRow) -> Self {
        UsageRowDto {
            day: opt_ms(r.day),
            account_id: r.account_id.map(|u| u.to_string()),
            workspace_id: r.workspace_id.map(|u| u.to_string()),
            meter: r.meter.as_str(),
            unit: r.meter.unit(),
            product: r.product,
            compute_id: r.compute_id.map(|u| u.to_string()),
            quantity: r.quantity,
            records: r.records,
        }
    }
}

/// UsageSummary.
#[derive(Serialize)]
pub struct UsageSummaryDto {
    pub start_time: i64,
    pub end_time: i64,
    pub rows: Vec<UsageRowDto>,
}

impl UsageSummaryDto {
    pub fn of((filter, rows): (UsageFilter, Vec<UsageRow>)) -> Self {
        UsageSummaryDto {
            start_time: ms(filter.start),
            end_time: ms(filter.end),
            rows: rows.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct StaffActionDto {
    pub id: String,
    pub at: i64,
    pub actor: String,
    pub roles: Vec<&'static str>,
    pub action: String,
    pub account_id: Option<String>,
    pub target: Option<String>,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

impl From<StaffAction> for StaffActionDto {
    fn from(a: StaffAction) -> Self {
        StaffActionDto {
            id: a.id.to_string(),
            at: ms(a.at),
            actor: a.actor,
            roles: a.roles.iter().map(|r| r.as_str()).collect(),
            action: a.action,
            account_id: a.account_id.map(|u| u.to_string()),
            target: a.target,
            before: a.before,
            after: a.after,
        }
    }
}

#[derive(Deserialize)]
pub struct AuditQueryDto {
    pub account_id: Option<String>,
    pub actor: Option<String>,
    pub max_results: Option<i64>,
    pub page_token: Option<String>,
}

#[derive(Serialize)]
pub struct SupportAccessDto {
    pub id: String,
    pub account_id: String,
    pub requested_by: String,
    pub reason: String,
    pub duration_hours: i32,
    /// pending, approved, denied, revoked, withdrawn, or expired.
    pub state: &'static str,
    pub requested_at: i64,
    pub decided_by: Option<String>,
    pub decided_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub revoked_by: Option<String>,
    pub revoked_at: Option<i64>,
}

impl SupportAccessDto {
    pub fn of(a: SupportAccess, now: DateTime<Utc>) -> Self {
        SupportAccessDto {
            id: a.id.to_string(),
            account_id: a.account_id.to_string(),
            state: a.shown_state(now),
            requested_by: a.requested_by,
            reason: a.reason,
            duration_hours: a.duration_hours,
            requested_at: ms(a.requested_at),
            decided_by: a.decided_by,
            decided_at: opt_ms(a.decided_at),
            expires_at: opt_ms(a.expires_at),
            revoked_by: a.revoked_by,
            revoked_at: opt_ms(a.revoked_at),
        }
    }
}

#[derive(Deserialize)]
pub struct AccountFilterDto {
    pub account_id: Option<String>,
}

#[derive(Deserialize)]
pub struct RequestSupportDto {
    pub account_id: String,
    pub reason: String,
    pub duration_hours: i32,
}

#[derive(Serialize)]
pub struct SupportWorkspaceDto {
    pub id: String,
    pub name: String,
    pub created_at: i64,
}

impl From<Workspace> for SupportWorkspaceDto {
    fn from(w: Workspace) -> Self {
        SupportWorkspaceDto {
            id: w.id.to_string(),
            name: w.name,
            created_at: ms(w.created_at),
        }
    }
}

/// Job metadata only: no payload, result or error.
#[derive(Serialize)]
pub struct SupportJobDto {
    pub id: String,
    pub workspace_id: String,
    pub kind: &'static str,
    pub status: &'static str,
    pub owner: String,
    pub attempt: i32,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

impl From<Job> for SupportJobDto {
    fn from(j: Job) -> Self {
        SupportJobDto {
            id: j.id.to_string(),
            workspace_id: j.workspace_id.to_string(),
            kind: j.kind.as_str(),
            status: j.status.as_str(),
            owner: j.owner,
            attempt: j.attempt,
            created_at: ms(j.created_at),
            finished_at: opt_ms(j.finished_at),
        }
    }
}

#[derive(Serialize)]
pub struct SupportViewDto {
    pub access: SupportAccessDto,
    pub account: AccountDto,
    pub workspaces: Vec<SupportWorkspaceDto>,
    pub jobs: Vec<SupportJobDto>,
}

impl SupportViewDto {
    pub fn of(v: SupportView, now: DateTime<Utc>) -> Self {
        SupportViewDto {
            access: SupportAccessDto::of(v.access, now),
            account: v.account.into(),
            workspaces: v.workspaces.into_iter().map(Into::into).collect(),
            jobs: v.jobs.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize)]
pub struct ClosureDto {
    pub account_id: String,
    pub state: &'static str,
    pub reason: String,
    pub requested_by: String,
    pub requested_at: i64,
    pub confirmed_by: Option<String>,
    pub confirmed_at: Option<i64>,
    pub export_ends_at: Option<i64>,
    pub deleted_at: Option<i64>,
    pub purge_state: Option<String>,
}

impl From<Closure> for ClosureDto {
    fn from(c: Closure) -> Self {
        ClosureDto {
            account_id: c.account_id.to_string(),
            state: c.state.as_str(),
            reason: c.reason,
            requested_by: c.requested_by,
            requested_at: ms(c.requested_at),
            confirmed_by: c.confirmed_by,
            confirmed_at: opt_ms(c.confirmed_at),
            export_ends_at: opt_ms(c.export_ends_at),
            deleted_at: opt_ms(c.deleted_at),
            purge_state: c.purge_state,
        }
    }
}

#[derive(Deserialize, Default)]
pub struct RequestClosureDto {
    #[serde(default)]
    pub reason: String,
}

#[derive(Serialize)]
pub struct NoticeDto {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    pub body: String,
    pub account_ids: Vec<String>,
    pub starts_at: i64,
    pub ends_at: Option<i64>,
    pub created_by: String,
    pub created_at: i64,
    pub withdrawn_at: Option<i64>,
    /// scheduled, active, ended or withdrawn.
    pub state: &'static str,
}

impl NoticeDto {
    pub fn of(n: Notice, now: DateTime<Utc>) -> Self {
        NoticeDto {
            id: n.id.to_string(),
            kind: n.kind.as_str(),
            state: n.state(now),
            title: n.title,
            body: n.body,
            account_ids: n.account_ids.iter().map(Uuid::to_string).collect(),
            starts_at: ms(n.starts_at),
            ends_at: opt_ms(n.ends_at),
            created_by: n.created_by,
            created_at: ms(n.created_at),
            withdrawn_at: opt_ms(n.withdrawn_at),
        }
    }
}

#[derive(Deserialize)]
pub struct PublishNoticeDto {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub account_ids: Vec<Uuid>,
    pub starts_at: Option<i64>,
    pub ends_at: Option<i64>,
}

impl From<PublishNoticeDto> for NoticeDraft {
    fn from(b: PublishNoticeDto) -> Self {
        NoticeDraft {
            kind: b.kind,
            title: b.title,
            body: b.body,
            account_ids: b.account_ids,
            starts_at: b.starts_at.and_then(DateTime::from_timestamp_millis),
            ends_at: b.ends_at.and_then(DateTime::from_timestamp_millis),
        }
    }
}
