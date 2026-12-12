//! Service principals, their client secrets and the OAuth client-credentials
//! token (identity_objects.rules: shown once, hashed, expiring; AC-ID-01).

use chrono::Duration;
use uuid::Uuid;

use super::account_admins::drop_role;
use super::{IdentityService, missing, parse_id};
use crate::domain::AccessTokenClaims;
use crate::domain::account_admin::AccountAdmin;
use crate::domain::identity::{
    ACCESS_TOKEN_SECS, ClientSecret, RoleGrant, SECRET_LIFETIME_DAYS, ServicePrincipal,
    client_secret, hash_secret, secret_account, secret_matches,
};
use crate::ports::UnitOfWork;
use lake_kernel::application::{AppError, AppResult};
use lake_kernel::domain::tuple::{object, user};
use lake_kernel::domain::{AdminLevel, AuthzKind, Principal, RelationTuple, Tenant, TupleOp};

/// The value of a new client secret, with its record (value shown once).
pub struct NewSecret {
    pub secret: ClientSecret,
    pub value: String,
}

/// An issued OAuth access token.
pub struct AccessToken {
    pub access_token: String,
    pub expires_in: i64,
}

async fn load_sp(uow: &mut dyn UnitOfWork, id: &str) -> AppResult<ServicePrincipal> {
    let uuid = parse_id("service_principal", id)?;
    uow.identity()
        .service_principal(uuid)
        .await?
        .ok_or_else(|| missing("service_principal", id))
}

fn unauthenticated() -> AppError {
    AppError::Unauthenticated("invalid client credentials".into())
}

impl IdentityService {
    pub async fn list_sps(&self, p: &Principal) -> AppResult<Vec<ServicePrincipal>> {
        self.core
            .guard("listServicePrincipals", p)
            .await?
            .authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        uow.identity().service_principals().await
    }

    pub async fn get_sp(&self, p: &Principal, id: &str) -> AppResult<ServicePrincipal> {
        self.core
            .guard("getServicePrincipal", p)
            .await?
            .authenticated()?;
        let mut uow = self.core.begin(p.tenant).await?;
        load_sp(uow.as_mut(), id).await
    }

    /// A new service principal; its creator holds SERVICE_PRINCIPAL_MANAGER
    /// and account admins manage it through `account`.
    pub async fn create_sp(
        &self,
        p: &Principal,
        display_name: &str,
        application_id: Option<Uuid>,
    ) -> AppResult<ServicePrincipal> {
        self.account_admin("createServicePrincipal", p).await?;
        if display_name.trim().is_empty() {
            return Err(AppError::invalid(
                "INVALID_PARAMETER_VALUE: displayName is required",
            ));
        }
        let sp = ServicePrincipal {
            id: self.core.new_id(),
            application_id: application_id.unwrap_or_else(|| self.core.new_id()),
            display_name: display_name.trim().to_string(),
            active: true,
            created_at: self.core.now(),
            created_by: p.name.clone(),
        };
        let mut uow = self.core.begin(p.tenant).await?;
        uow.identity().insert_sp(&sp).await?;
        let creator = RoleGrant {
            target: sp.id,
            role: AdminLevel::ServicePrincipalManager,
            principal: format!("users/{}", p.name),
            subject: user(&p.name),
        };
        uow.identity()
            .replace_roles(sp.id, std::slice::from_ref(&creator))
            .await?;
        let on = object(AuthzKind::ServicePrincipal, sp.id);
        let ops = [
            TupleOp::Write(RelationTuple::new(
                object(AuthzKind::Account, p.tenant.account_id),
                "account",
                on.clone(),
            )),
            TupleOp::Write(RelationTuple::new(creator.subject, "manager", on)),
        ];
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(sp)
    }

    /// displayName and active; deactivating refuses its tokens at once.
    pub async fn patch_sp(
        &self,
        p: &Principal,
        id: &str,
        display_name: Option<String>,
        active: Option<bool>,
    ) -> AppResult<ServicePrincipal> {
        self.account_admin("patchServicePrincipal", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let mut sp = load_sp(uow.as_mut(), id).await?;
        if let Some(d) = display_name.filter(|d| !d.trim().is_empty()) {
            sp.display_name = d;
        }
        if let Some(a) = active {
            sp.active = a;
        }
        uow.identity().update_sp(&sp).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(sp)
    }

    /// Removes the service principal, its secrets and the roles on it.
    pub async fn delete_sp(&self, p: &Principal, id: &str) -> AppResult<()> {
        self.account_admin("deleteServicePrincipal", p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let sp = load_sp(uow.as_mut(), id).await?;
        let on = object(AuthzKind::ServicePrincipal, sp.id);
        let mut ops = vec![TupleOp::Delete(RelationTuple::new(
            object(AuthzKind::Account, p.tenant.account_id),
            "account",
            on.clone(),
        ))];
        for r in uow.identity().roles(sp.id).await? {
            ops.push(TupleOp::Delete(RelationTuple::new(
                r.subject,
                r.role.grant_relation(),
                on.clone(),
            )));
        }
        uow.identity().replace_roles(sp.id, &[]).await?;
        let holder = AccountAdmin::service_principal(sp.application_id);
        ops.extend(drop_role(uow.as_mut(), p, &holder).await?);
        uow.identity().delete_sp(sp.id).await?;
        uow.outbox().enqueue(&ops).await?;
        self.core.commit(uow, p.tenant).await
    }

    async fn sp_manager(
        &self,
        op: &'static str,
        p: &Principal,
        id: &str,
    ) -> AppResult<(Box<dyn UnitOfWork>, ServicePrincipal)> {
        let g = self.core.guard(op, p).await?;
        let mut uow = self.core.begin(p.tenant).await?;
        let sp = load_sp(uow.as_mut(), id).await?;
        g.check(
            "check service_principal SERVICE_PRINCIPAL_MANAGER",
            AuthzKind::ServicePrincipal,
            sp.id,
        )
        .await?;
        Ok((uow, sp))
    }

    pub async fn list_secrets(&self, p: &Principal, id: &str) -> AppResult<Vec<ClientSecret>> {
        let (mut uow, sp) = self
            .sp_manager("listServicePrincipalSecrets", p, id)
            .await?;
        uow.identity().secrets(sp.id).await
    }

    /// A new client secret; its value is in this answer only.
    pub async fn create_secret(&self, p: &Principal, id: &str) -> AppResult<NewSecret> {
        let (mut uow, sp) = self
            .sp_manager("createServicePrincipalSecret", p, id)
            .await?;
        let value = client_secret(p.tenant.account_id, self.core.new_id(), self.core.new_id());
        let now = self.core.now();
        let secret = ClientSecret {
            id: self.core.new_id(),
            sp_id: sp.id,
            hash: hash_secret(&value),
            hint: value
                .chars()
                .rev()
                .take(4)
                .collect::<String>()
                .chars()
                .rev()
                .collect(),
            created_at: now,
            expires_at: now + Duration::days(SECRET_LIFETIME_DAYS),
        };
        uow.identity().insert_secret(&secret).await?;
        self.core.commit(uow, p.tenant).await?;
        Ok(NewSecret { secret, value })
    }

    /// Revokes a client secret.
    pub async fn delete_secret(&self, p: &Principal, id: &str, secret: &str) -> AppResult<()> {
        let (mut uow, sp) = self
            .sp_manager("deleteServicePrincipalSecret", p, id)
            .await?;
        let secret_id = parse_id("secret", secret)?;
        if !uow.identity().delete_secret(sp.id, secret_id).await? {
            return Err(missing("secret", secret));
        }
        self.core.commit(uow, p.tenant).await
    }

    /// issueOAuthToken (client credentials): a short-lived platform token
    /// for an active service principal with an unexpired secret, acting in
    /// the account's default workspace (`ws` picks another).
    pub async fn issue_token(
        &self,
        client_id: &str,
        client_secret: &str,
        workspace: Option<Uuid>,
    ) -> AppResult<AccessToken> {
        let account = secret_account(client_secret).ok_or_else(unauthenticated)?;
        let app = Uuid::parse_str(client_id).map_err(|_| unauthenticated())?;
        let home = super::super::tenancy::load(&self.core, account)
            .await
            .map_err(|_| unauthenticated())?;
        let tenant = match workspace {
            Some(w) => Tenant {
                account_id: account,
                workspace_id: w,
            },
            None => crate::application::tenancy::provisioning::tenant_of(&home),
        };
        let now = self.core.now();
        let mut uow = self.core.begin(tenant).await?;
        let sp = uow.identity().sp_by_application(app).await?;
        let sp = sp.filter(|s| s.active).ok_or_else(unauthenticated)?;
        let secrets = uow.identity().secrets(sp.id).await?;
        let valid = secrets
            .iter()
            .any(|s| s.expires_at > now && secret_matches(client_secret, &s.hash));
        if !valid {
            return Err(unauthenticated());
        }
        let exp = (now + Duration::seconds(ACCESS_TOKEN_SECS)).timestamp();
        let claims = AccessTokenClaims::new(&sp.principal_name(), tenant, exp);
        let signed = self.core.deps.tokens.sign_access(&claims)?;
        Ok(AccessToken {
            access_token: format!("oauth:{signed}"),
            expires_in: ACCESS_TOKEN_SECS,
        })
    }

    /// The principal an `oauth:` token stands for (still active).
    pub async fn authenticate_access(&self, signed: &str) -> AppResult<Principal> {
        let claims = self
            .core
            .deps
            .tokens
            .verify_access(signed, self.core.now())?;
        let tenant = Tenant {
            account_id: claims.acc,
            workspace_id: claims.ws,
        };
        let app = Uuid::parse_str(&claims.sub).map_err(|_| unauthenticated())?;
        let mut uow = self.core.begin(tenant).await?;
        let sp = uow.identity().sp_by_application(app).await?;
        if !sp.is_some_and(|s| s.active) {
            return Err(AppError::Unauthenticated(
                "the service principal is deactivated or deleted".into(),
            ));
        }
        Ok(Principal::new(claims.sub, tenant, true))
    }
}
