//! Credits and commitments (BILLING_ADMIN): grants, prepaid and minimum
//! commitments. Drawing them down happens in the cycle close.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Ctx;
use crate::domain::credits::{Commitment, CommitmentKind, Credit, CreditGrant};
use crate::domain::invoices::whole_cents;
use lake_kernel::application::AppResult;

#[derive(Clone)]
pub struct CreditService {
    ctx: Arc<Ctx>,
}

impl CreditService {
    pub(super) fn new(ctx: Arc<Ctx>) -> Self {
        CreditService { ctx }
    }

    /// Credits of one account or all, newest grant first.
    pub async fn list(&self, account: Option<Uuid>) -> AppResult<Vec<Credit>> {
        self.ctx.store.credits(account).await
    }

    /// grantCredit: a trial or promotion credit in whole cents.
    pub async fn grant(
        &self,
        account: Uuid,
        grant: &CreditGrant<'_>,
        by: &str,
    ) -> AppResult<Credit> {
        let account = self.ctx.account(account).await?;
        whole_cents("amount_micros", grant.amount_micros)?;
        let credit = Credit::grant((self.ctx.new_id(), account.id), grant, by, self.ctx.now())?;
        self.ctx.store.insert_credit(&credit).await?;
        Ok(credit)
    }

    /// Commitments of one account or all.
    pub async fn commitments(&self, account: Option<Uuid>) -> AppResult<Vec<Commitment>> {
        self.ctx.store.commitments(account).await
    }

    /// createCommitment: a prepaid commitment adds the credit usage draws
    /// down; a minimum one bills its shortfall when its term ends.
    pub async fn commit(
        &self,
        account: Uuid,
        (kind, amount_micros): (&str, i64),
        term: (DateTime<Utc>, DateTime<Utc>),
        by: &str,
    ) -> AppResult<Commitment> {
        let account = self.ctx.account(account).await?;
        whole_cents("amount_micros", amount_micros)?;
        let kind = CommitmentKind::parse(kind)?;
        let commitment = Commitment::new(
            (self.ctx.new_id(), account.id),
            (kind, amount_micros),
            term,
            by,
            self.ctx.now(),
        )?;
        let credit = commitment.prepaid_credit(self.ctx.new_id());
        self.ctx
            .store
            .insert_commitment(&commitment, credit.as_ref())
            .await?;
        Ok(commitment)
    }
}
