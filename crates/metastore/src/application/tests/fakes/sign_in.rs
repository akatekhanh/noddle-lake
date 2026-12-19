//! In-memory SignInRepository and SignInIndex (migration 0036), and a
//! recording identity provider.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{Mem, MemUow};
use crate::domain::identity::ScimUser;
use crate::ports::{IdentityProviderAdmin, Invitation, SignInIndex, SignInRepository};
use lake_kernel::application::{AppError, AppResult};

fn matches(u: &ScimUser, email: &str) -> bool {
    u.user_name.to_lowercase() == email || u.email.as_deref() == Some(email)
}

#[async_trait]
impl SignInRepository for MemUow {
    async fn users_by_email(&mut self, email: &str) -> AppResult<Vec<ScimUser>> {
        let email = email.to_lowercase();
        let rows = &self.work.phase9.identity.users;
        Ok(rows
            .iter()
            .filter(|u| matches(u, &email))
            .cloned()
            .collect())
    }

    async fn bound_user(&mut self, issuer: &str, subject: &str) -> AppResult<Option<ScimUser>> {
        let ids = &self.work.phase9.identity;
        let Some((user, _, _)) = ids
            .logins
            .iter()
            .find(|(_, i, s)| i == issuer && s == subject)
        else {
            return Ok(None);
        };
        Ok(ids.users.iter().find(|u| u.id == *user).cloned())
    }

    async fn subject_of(&mut self, user: Uuid, issuer: &str) -> AppResult<Option<String>> {
        let ids = &self.work.phase9.identity;
        Ok(ids
            .logins
            .iter()
            .find(|(u, i, _)| *u == user && i == issuer)
            .map(|(_, _, s)| s.clone()))
    }

    async fn bind(
        &mut self,
        user: Uuid,
        (issuer, subject): (&str, &str),
        _at: DateTime<Utc>,
    ) -> AppResult<()> {
        let logins = &mut self.work.phase9.identity.logins;
        if logins
            .iter()
            .any(|(u, i, s)| i == issuer && (s == subject || *u == user))
        {
            return Err(AppError::AlreadyExists("ALREADY_EXISTS: bound".into()));
        }
        logins.push((user, issuer.to_string(), subject.to_string()));
        Ok(())
    }
}

/// The committed users of the (single) fake account.
pub struct MemSignInIndex(pub Arc<Mutex<Mem>>, pub Uuid);

#[async_trait]
impl SignInIndex for MemSignInIndex {
    async fn accounts_with_email(&self, email: &str) -> AppResult<Vec<Uuid>> {
        let mem = self.0.lock().unwrap();
        let email = email.to_lowercase();
        let any = mem
            .phase9
            .identity
            .users
            .iter()
            .any(|u| u.active && matches(u, &email));
        Ok(if any { vec![self.1] } else { vec![] })
    }
}

/// An identity provider that records what it was asked.
#[derive(Default)]
pub struct RecordingIdp(pub Mutex<Vec<String>>);

#[async_trait]
impl IdentityProviderAdmin for RecordingIdp {
    fn enabled(&self) -> bool {
        true
    }
    async fn ensure_organization(&self, account: &str) -> AppResult<()> {
        self.0.lock().unwrap().push(format!("org {account}"));
        Ok(())
    }
    async fn invite(&self, account: &str, email: &str, _: Option<&str>) -> AppResult<Invitation> {
        self.0
            .lock()
            .unwrap()
            .push(format!("invite {account} {email}"));
        Ok(Invitation::Sent)
    }
    async fn remove(&self, account: &str, email: &str) -> AppResult<()> {
        self.0
            .lock()
            .unwrap()
            .push(format!("remove {account} {email}"));
        Ok(())
    }
}
