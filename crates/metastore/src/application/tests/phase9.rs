//! Phase-9 fixtures and the recording drivers of its operations.

use std::collections::BTreeMap;

use uuid::Uuid;

use super::fakes::Harness;
use super::{Seeded, int};
use crate::application::identity::{RuleSet, UserChange, etag};
use crate::domain::identity::PolicyRecord;
use lake_catalog::application::objects::{NewObject, NewVersion, ObjectUpdate, SpecRequest};
use lake_catalog::domain::objects::FunctionParam;
use lake_catalog::domain::{ObjectSpec, SecurableKind};
use lake_kernel::application::{AppError, PageRequest};
use lake_kernel::domain::{Principal, Tenant};

type Outcome = Option<Result<(), AppError>>;

const SK: [SecurableKind; 7] = [
    SecurableKind::Volume,
    SecurableKind::Function,
    SecurableKind::RegisteredModel,
    SecurableKind::StorageCredential,
    SecurableKind::ExternalLocation,
    SecurableKind::Connection,
    SecurableKind::ServiceCredential,
];

/// A create request of `kind` named `name` (schema objects in c.s).
pub(super) fn new_object(kind: SecurableKind, name: &str) -> NewObject {
    let spec = match kind {
        SecurableKind::Volume => SpecRequest::Volume {
            volume_type: "MANAGED".into(),
            storage_location: None,
        },
        SecurableKind::Function => SpecRequest::Function {
            input_params: vec![FunctionParam {
                name: "x".into(),
                type_text: "BIGINT".into(),
            }],
            data_type: "BIGINT".into(),
            routine_body: Some("SQL".into()),
            routine_definition: "x + 1".into(),
        },
        SecurableKind::RegisteredModel => SpecRequest::RegisteredModel,
        SecurableKind::StorageCredential => SpecRequest::StorageCredential {
            kind: "s3_role".into(),
            role_arn: Some("arn:aws:iam::000000000000:role/example".into()),
            access_key_id: None,
            secret_access_key: None,
            read_only: false,
        },
        SecurableKind::ExternalLocation => SpecRequest::ExternalLocation {
            url: format!("s3://external-example/{name}"),
            credential_name: "sc1".into(),
            read_only: false,
        },
        SecurableKind::Connection => SpecRequest::Connection {
            connection_type: "POSTGRESQL".into(),
            options: BTreeMap::from([("host".into(), "db.example".into())]),
        },
        _ => SpecRequest::ServiceCredential {
            role_arn: "arn:aws:iam::000000000000:role/service".into(),
        },
    };
    let schema = lake_catalog::domain::objects::in_schema(kind);
    NewObject {
        catalog_name: schema.then(|| "c".into()),
        schema_name: schema.then(|| "s".into()),
        name: name.into(),
        comment: None,
        spec,
    }
}

/// The name an object is addressed by (full name for schema objects).
pub(super) fn named(kind: SecurableKind, name: &str) -> String {
    if lake_catalog::domain::objects::in_schema(kind) {
        format!("c.s.{name}")
    } else {
        name.to_string()
    }
}

/// Objects `<k>1` (used) and `<k>2` (spare) of every type, model version 1,
/// users u1/u2, service principals bot/bot2 (bot with a secret), policies,
/// scopes and a token; assignments go in workspace w2.
pub(super) async fn seed_phase9(h: &Harness) {
    let admin = int("admin");
    let s = &h.services;
    for kind in SK {
        let prefix = short(kind);
        // sc1 first: locations name it.
        for n in [1, 2] {
            let req = new_object(kind, &format!("{prefix}{n}"));
            s.objects.create(&admin, req).await.unwrap();
        }
    }
    let model = s
        .objects
        .get(&admin, SecurableKind::RegisteredModel, "c.s.m1")
        .await
        .unwrap();
    let ObjectSpec::RegisteredModel {
        storage_location, ..
    } = &model.spec
    else {
        panic!("not a model");
    };
    let v = NewVersion {
        source: format!("{storage_location}/v1"),
        comment: None,
        run_id: None,
    };
    s.objects.create_version(&admin, "c.s.m1", v).await.unwrap();
    s.objects
        .set_alias(&admin, "c.s.m1", "spare", 1)
        .await
        .unwrap();
    seed_identity(h).await;
}

async fn seed_identity(h: &Harness) {
    let admin = int("admin");
    let s = &h.services;
    for name in ["u1@example.com", "u2@example.com"] {
        let req = UserChange {
            user_name: Some(name.into()),
            ..Default::default()
        };
        s.identity.create_user(&admin, req).await.unwrap();
    }
    for name in ["bot", "bot2"] {
        s.identity.create_sp(&admin, name, None).await.unwrap();
    }
    let bot = sp_id(h, "bot").to_string();
    for _ in 0..2 {
        s.identity.create_secret(&admin, &bot).await.unwrap();
    }
    let wo = &s.workspace_objects;
    for name in ["p1", "p2"] {
        wo.create_policy(&admin, policy(name)).await.unwrap();
    }
    for name in ["scope1", "scope2"] {
        wo.create_scope(&admin, name).await.unwrap();
    }
    s.identity.create_token(&admin, None, None).await.unwrap();
    // The seed's own explain calls are not the tests' business.
    h.authz.explained.lock().unwrap().clear();
}

fn short(kind: SecurableKind) -> &'static str {
    match kind {
        SecurableKind::Volume => "v",
        SecurableKind::Function => "f",
        SecurableKind::RegisteredModel => "m",
        SecurableKind::StorageCredential => "sc",
        SecurableKind::ExternalLocation => "loc",
        SecurableKind::Connection => "conn",
        _ => "svc",
    }
}

/// An unrestricted policy (no limit narrows the default ones).
pub(super) fn policy(name: &str) -> PolicyRecord {
    PolicyRecord {
        id: Uuid::nil(),
        workspace_id: Uuid::nil(),
        name: name.into(),
        engines: vec![],
        sizes: vec![],
        max_workers: None,
        allow_serverless: true,
        max_auto_stop_minutes: None,
    }
}

pub(super) fn sp_id(h: &Harness, name: &str) -> Uuid {
    let mem = h.mem.lock().unwrap();
    mem.phase9
        .identity
        .sps
        .iter()
        .find(|s| s.display_name == name)
        .unwrap()
        .id
}

fn sp_app(h: &Harness, name: &str) -> Uuid {
    let mem = h.mem.lock().unwrap();
    let sps = &mem.phase9.identity.sps;
    sps.iter()
        .find(|s| s.display_name == name)
        .unwrap()
        .application_id
}

fn user_id(h: &Harness, name: &str) -> String {
    let mem = h.mem.lock().unwrap();
    let users = &mem.phase9.identity.users;
    users
        .iter()
        .find(|u| u.user_name == name)
        .unwrap()
        .id
        .to_string()
}

fn first<T: Clone>(h: &Harness, pick: impl Fn(&super::fakes::Mem) -> Vec<T>) -> T {
    pick(&h.mem.lock().unwrap()).first().cloned().unwrap()
}

/// One kind's CRUD operation, by its operationId prefix and type name.
async fn drive_object(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.objects;
    let kind = SK.into_iter().find(|k| {
        let ops = lake_catalog::application::objects::ops_of(*k).unwrap();
        [ops.list, ops.create, ops.get, ops.update, ops.delete].contains(&op)
    })?;
    let ops = lake_catalog::application::objects::ops_of(kind).unwrap();
    let used = named(kind, &format!("{}1", short(kind)));
    let spare = named(kind, &format!("{}2", short(kind)));
    let pg = PageRequest::default();
    let at = (Some("c"), Some("s"));
    Some(if op == ops.list {
        s.list(p, kind, at, pg).await.map(drop)
    } else if op == ops.create {
        let name = format!("{}9", short(kind));
        s.create(p, new_object(kind, &name)).await.map(drop)
    } else if op == ops.get {
        s.get(p, kind, &used).await.map(drop)
    } else if op == ops.update {
        let req = ObjectUpdate {
            comment: Some("changed".into()),
            ..Default::default()
        };
        s.update(p, kind, &used, req).await.map(drop)
    } else {
        s.delete(p, kind, &spare, false).await.map(drop)
    })
}

async fn drive_models(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.objects;
    Some(match op {
        "listModelVersions" => s.versions(p, "c.s.m1").await.map(drop),
        "createModelVersion" => {
            let model = s.get(p, SecurableKind::RegisteredModel, "c.s.m1").await;
            let Ok(ObjectSpec::RegisteredModel {
                storage_location, ..
            }) = model.map(|m| m.spec)
            else {
                panic!("no model");
            };
            h.authz.take();
            let v = NewVersion {
                source: format!("{storage_location}/v2"),
                comment: None,
                run_id: None,
            };
            s.create_version(p, "c.s.m1", v).await.map(drop)
        }
        "setRegisteredModelAlias" => s.set_alias(p, "c.s.m1", "champion", 1).await.map(drop),
        "deleteRegisteredModelAlias" => s.delete_alias(p, "c.s.m1", "spare").await,
        _ => return None,
    })
}

async fn drive_identity(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.identity;
    let u1 = || user_id(h, "u1@example.com");
    let bot = || sp_id(h, "bot").to_string();
    Some(match op {
        "listUsers" => s.list_users(p, None).await.map(drop),
        "createUser" => {
            let req = UserChange {
                user_name: Some("u9@example.com".into()),
                ..Default::default()
            };
            s.create_user(p, req).await.map(drop)
        }
        "getUser" => s.get_user(p, &u1()).await.map(drop),
        "patchUser" => {
            let req = UserChange {
                display_name: Some("U One".into()),
                ..Default::default()
            };
            s.patch_user(p, &u1(), req).await.map(drop)
        }
        "deleteUser" => s.delete_user(p, &user_id(h, "u2@example.com")).await,
        "listServicePrincipals" => s.list_sps(p).await.map(drop),
        "createServicePrincipal" => s.create_sp(p, "bot9", None).await.map(drop),
        "getServicePrincipal" => s.get_sp(p, &bot()).await.map(drop),
        "patchServicePrincipal" => s
            .patch_sp(p, &bot(), Some("bot".into()), Some(true))
            .await
            .map(drop),
        "deleteServicePrincipal" => s.delete_sp(p, &sp_id(h, "bot2").to_string()).await,
        _ => return drive_sp_extras(h, op, p).await,
    })
}

async fn drive_sp_extras(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.identity;
    let bot = || sp_id(h, "bot").to_string();
    Some(match op {
        "listServicePrincipalSecrets" => s.list_secrets(p, &bot()).await.map(drop),
        "createServicePrincipalSecret" => s.create_secret(p, &bot()).await.map(drop),
        "deleteServicePrincipalSecret" => {
            let secret = first(h, |m| {
                m.phase9.identity.secrets.iter().map(|x| x.id).collect()
            });
            s.delete_secret(p, &bot(), &secret.to_string()).await
        }
        "getRuleSet" => s.get_rule_set(p, &rule_set_name(h)).await.map(drop),
        "updateRuleSet" => {
            let req = RuleSet {
                name: rule_set_name(h),
                etag: bot_etag(h),
                grant_rules: vec![("SERVICE_PRINCIPAL_USER".into(), vec!["users/eve".into()])],
            };
            s.update_rule_set(p, req).await.map(drop)
        }
        _ => return None,
    })
}

fn rule_set_name(h: &Harness) -> String {
    let acc = Tenant::dev().account_id;
    format!(
        "accounts/{acc}/servicePrincipals/{}/ruleSets/default",
        sp_app(h, "bot")
    )
}

fn bot_etag(h: &Harness) -> String {
    let bot = sp_id(h, "bot");
    let mem = h.mem.lock().unwrap();
    let roles: Vec<_> = mem
        .phase9
        .identity
        .roles
        .iter()
        .filter(|r| r.target == bot)
        .cloned()
        .collect();
    etag(&roles)
}

async fn drive_workspace(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    let s = &h.services.identity;
    let w = &h.services.workspace_objects;
    let ws = &ids.workspace;
    let dev = Tenant::dev().workspace_id.to_string();
    let acl = || vec![("bob".to_string(), "CAN_USE".to_string())];
    Some(match op {
        "listWorkspaceAssignments" => s.list_assignments(p, ws).await.map(drop),
        "setWorkspaceAssignment" => {
            let e = ["SQL_ACCESS".to_string()];
            s.set_assignment(p, ws, "carol", &e).await.map(drop)
        }
        "deleteWorkspaceAssignment" => {
            let e = ["WORKSPACE_ACCESS".to_string()];
            s.set_assignment(&int("admin"), ws, "dave", &e)
                .await
                .unwrap();
            h.authz.take();
            s.delete_assignment(p, ws, "dave").await
        }
        "getObjectPermissions" => w.get_permissions(p, "tokens", &dev).await.map(drop),
        "setObjectPermissions" => w.set_permissions(p, "tokens", &dev, &acl()).await.map(drop),
        "updateObjectPermissions" => w
            .update_permissions(p, "tokens", &dev, &acl())
            .await
            .map(drop),
        "getObjectPermissionLevels" => w.permission_levels(p, "tokens", &dev).await.map(drop),
        _ => return drive_policies_scopes(h, op, p).await,
    })
}

async fn drive_policies_scopes(h: &Harness, op: &str, p: &Principal) -> Outcome {
    let s = &h.services.identity;
    let w = &h.services.workspace_objects;
    let policy_id = |n: &str| {
        let mem = h.mem.lock().unwrap();
        let ps = &mem.phase9.identity.policies;
        ps.iter().find(|x| x.name == n).unwrap().id.to_string()
    };
    let scope_id = |n: &str| {
        let mem = h.mem.lock().unwrap();
        let sc = &mem.phase9.identity.scopes;
        sc.iter().find(|x| x.name == n).unwrap().id.to_string()
    };
    Some(match op {
        "listComputePolicies" => w.list_policies(p).await.map(drop),
        "createComputePolicy" => w.create_policy(p, policy("p9")).await.map(drop),
        "updateComputePolicy" => w
            .update_policy(p, &policy_id("p1"), policy("p1"))
            .await
            .map(drop),
        "deleteComputePolicy" => w.delete_policy(p, &policy_id("p2")).await,
        "listSecretScopes" => w.list_scopes(p).await.map(drop),
        "createSecretScope" => w.create_scope(p, "scope9").await.map(drop),
        "deleteSecretScope" => w.delete_scope(p, &scope_id("scope2")).await,
        "listSecrets" => w.list_secrets(p, &scope_id("scope1")).await.map(drop),
        "listTokens" => s.list_tokens(p).await.map(drop),
        "createToken" => s.create_token(p, None, None).await.map(drop),
        "revokeToken" => {
            let t = first(h, |m| {
                m.phase9.identity.tokens.iter().map(|x| x.id).collect()
            });
            s.revoke_token(p, &t.to_string()).await
        }
        _ => return None,
    })
}

/// Drivers of the phase-9 operations.
pub(super) async fn drive_phase9(h: &Harness, op: &str, p: &Principal, ids: &Seeded) -> Outcome {
    let mut outcome = drive_object(h, op, p).await;
    if outcome.is_none() {
        outcome = drive_models(h, op, p).await;
    }
    if outcome.is_none() {
        outcome = drive_identity(h, op, p).await;
    }
    if outcome.is_none() {
        outcome = drive_workspace(h, op, p, ids).await;
    }
    outcome
}
