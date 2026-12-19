//! Routes of phase 9 (Unity Catalog completeness and the Databricks
//! permission model), kept apart from the area tables (`routes`) so each
//! stays small. `all_routes()` serves both; the contract guards check both.

mod identity;
mod meta;
mod workspace;

pub use meta::{AUDITED_BODIES9, SERVICES9};

use axum::routing::on;

use super::{Route, route, uc};

/// The phase-9 operations, as the area tables in `routes`.
pub const ROUTES9: &[Route] = &[
    route("listVolumes", "get", "/2.1/unity-catalog/volumes", |f| {
        on(f, uc::objects::list::<{ uc::objects::VOLUME }>)
    }),
    route("createVolume", "post", "/2.1/unity-catalog/volumes", |f| {
        on(f, uc::objects::create::<{ uc::objects::VOLUME }>)
    }),
    route(
        "getVolume",
        "get",
        "/2.1/unity-catalog/volumes/{name}",
        |f| on(f, uc::objects::get::<{ uc::objects::VOLUME }>),
    ),
    route(
        "updateVolume",
        "patch",
        "/2.1/unity-catalog/volumes/{name}",
        |f| on(f, uc::objects::update::<{ uc::objects::VOLUME }>),
    ),
    route(
        "deleteVolume",
        "delete",
        "/2.1/unity-catalog/volumes/{name}",
        |f| on(f, uc::objects::delete::<{ uc::objects::VOLUME }>),
    ),
    route(
        "listFunctions",
        "get",
        "/2.1/unity-catalog/functions",
        |f| on(f, uc::objects::list::<{ uc::objects::FUNCTION }>),
    ),
    route(
        "createFunction",
        "post",
        "/2.1/unity-catalog/functions",
        |f| on(f, uc::objects::create::<{ uc::objects::FUNCTION }>),
    ),
    route(
        "getFunction",
        "get",
        "/2.1/unity-catalog/functions/{name}",
        |f| on(f, uc::objects::get::<{ uc::objects::FUNCTION }>),
    ),
    route(
        "updateFunction",
        "patch",
        "/2.1/unity-catalog/functions/{name}",
        |f| on(f, uc::objects::update::<{ uc::objects::FUNCTION }>),
    ),
    route(
        "deleteFunction",
        "delete",
        "/2.1/unity-catalog/functions/{name}",
        |f| on(f, uc::objects::delete::<{ uc::objects::FUNCTION }>),
    ),
    route(
        "listRegisteredModels",
        "get",
        "/2.1/unity-catalog/models",
        |f| on(f, uc::objects::list::<{ uc::objects::MODEL }>),
    ),
    route(
        "createRegisteredModel",
        "post",
        "/2.1/unity-catalog/models",
        |f| on(f, uc::objects::create::<{ uc::objects::MODEL }>),
    ),
    route(
        "getRegisteredModel",
        "get",
        "/2.1/unity-catalog/models/{full_name}",
        |f| on(f, uc::objects::get::<{ uc::objects::MODEL }>),
    ),
    route(
        "updateRegisteredModel",
        "patch",
        "/2.1/unity-catalog/models/{full_name}",
        |f| on(f, uc::objects::update::<{ uc::objects::MODEL }>),
    ),
    route(
        "deleteRegisteredModel",
        "delete",
        "/2.1/unity-catalog/models/{full_name}",
        |f| on(f, uc::objects::delete::<{ uc::objects::MODEL }>),
    ),
    route(
        "listStorageCredentials",
        "get",
        "/2.1/unity-catalog/storage-credentials",
        |f| on(f, uc::objects::list::<{ uc::objects::STORAGE_CREDENTIAL }>),
    ),
    route(
        "createStorageCredential",
        "post",
        "/2.1/unity-catalog/storage-credentials",
        |f| {
            on(
                f,
                uc::objects::create::<{ uc::objects::STORAGE_CREDENTIAL }>,
            )
        },
    ),
    route(
        "getStorageCredential",
        "get",
        "/2.1/unity-catalog/storage-credentials/{name}",
        |f| on(f, uc::objects::get::<{ uc::objects::STORAGE_CREDENTIAL }>),
    ),
    route(
        "updateStorageCredential",
        "patch",
        "/2.1/unity-catalog/storage-credentials/{name}",
        |f| {
            on(
                f,
                uc::objects::update::<{ uc::objects::STORAGE_CREDENTIAL }>,
            )
        },
    ),
    route(
        "deleteStorageCredential",
        "delete",
        "/2.1/unity-catalog/storage-credentials/{name}",
        |f| {
            on(
                f,
                uc::objects::delete::<{ uc::objects::STORAGE_CREDENTIAL }>,
            )
        },
    ),
    route(
        "listExternalLocations",
        "get",
        "/2.1/unity-catalog/external-locations",
        |f| on(f, uc::objects::list::<{ uc::objects::EXTERNAL_LOCATION }>),
    ),
    route(
        "createExternalLocation",
        "post",
        "/2.1/unity-catalog/external-locations",
        |f| on(f, uc::objects::create::<{ uc::objects::EXTERNAL_LOCATION }>),
    ),
    route(
        "getExternalLocation",
        "get",
        "/2.1/unity-catalog/external-locations/{name}",
        |f| on(f, uc::objects::get::<{ uc::objects::EXTERNAL_LOCATION }>),
    ),
    route(
        "updateExternalLocation",
        "patch",
        "/2.1/unity-catalog/external-locations/{name}",
        |f| on(f, uc::objects::update::<{ uc::objects::EXTERNAL_LOCATION }>),
    ),
    route(
        "deleteExternalLocation",
        "delete",
        "/2.1/unity-catalog/external-locations/{name}",
        |f| on(f, uc::objects::delete::<{ uc::objects::EXTERNAL_LOCATION }>),
    ),
    route(
        "listConnections",
        "get",
        "/2.1/unity-catalog/connections",
        |f| on(f, uc::objects::list::<{ uc::objects::CONNECTION }>),
    ),
    route(
        "createConnection",
        "post",
        "/2.1/unity-catalog/connections",
        |f| on(f, uc::objects::create::<{ uc::objects::CONNECTION }>),
    ),
    route(
        "getConnection",
        "get",
        "/2.1/unity-catalog/connections/{name}",
        |f| on(f, uc::objects::get::<{ uc::objects::CONNECTION }>),
    ),
    route(
        "updateConnection",
        "patch",
        "/2.1/unity-catalog/connections/{name}",
        |f| on(f, uc::objects::update::<{ uc::objects::CONNECTION }>),
    ),
    route(
        "deleteConnection",
        "delete",
        "/2.1/unity-catalog/connections/{name}",
        |f| on(f, uc::objects::delete::<{ uc::objects::CONNECTION }>),
    ),
    route(
        "listServiceCredentials",
        "get",
        "/2.1/unity-catalog/credentials",
        |f| on(f, uc::objects::list::<{ uc::objects::SERVICE_CREDENTIAL }>),
    ),
    route(
        "createServiceCredential",
        "post",
        "/2.1/unity-catalog/credentials",
        |f| {
            on(
                f,
                uc::objects::create::<{ uc::objects::SERVICE_CREDENTIAL }>,
            )
        },
    ),
    route(
        "getServiceCredential",
        "get",
        "/2.1/unity-catalog/credentials/{name}",
        |f| on(f, uc::objects::get::<{ uc::objects::SERVICE_CREDENTIAL }>),
    ),
    route(
        "updateServiceCredential",
        "patch",
        "/2.1/unity-catalog/credentials/{name}",
        |f| {
            on(
                f,
                uc::objects::update::<{ uc::objects::SERVICE_CREDENTIAL }>,
            )
        },
    ),
    route(
        "deleteServiceCredential",
        "delete",
        "/2.1/unity-catalog/credentials/{name}",
        |f| {
            on(
                f,
                uc::objects::delete::<{ uc::objects::SERVICE_CREDENTIAL }>,
            )
        },
    ),
    route(
        "listModelVersions",
        "get",
        "/2.1/unity-catalog/models/{full_name}/versions",
        |f| on(f, uc::objects::list_versions),
    ),
    route(
        "createModelVersion",
        "post",
        "/2.1/unity-catalog/models/{full_name}/versions",
        |f| on(f, uc::objects::create_version),
    ),
    route(
        "createAgentVersion",
        "post",
        "/2.1/unity-catalog/models/{full_name}/agent-versions",
        |f| on(f, uc::objects::create_agent_version),
    ),
    route(
        "setRegisteredModelAlias",
        "put",
        "/2.1/unity-catalog/models/{full_name}/aliases/{alias}",
        |f| on(f, uc::objects::set_alias),
    ),
    route(
        "deleteRegisteredModelAlias",
        "delete",
        "/2.1/unity-catalog/models/{full_name}/aliases/{alias}",
        |f| on(f, uc::objects::delete_alias),
    ),
    route("listUsers", "get", "/2.0/preview/scim/v2/Users", |f| {
        on(f, identity::list_users)
    }),
    route("createUser", "post", "/2.0/preview/scim/v2/Users", |f| {
        on(f, identity::create_user)
    }),
    route("getUser", "get", "/2.0/preview/scim/v2/Users/{id}", |f| {
        on(f, identity::get_user)
    }),
    route(
        "patchUser",
        "patch",
        "/2.0/preview/scim/v2/Users/{id}",
        |f| on(f, identity::patch_user),
    ),
    route(
        "deleteUser",
        "delete",
        "/2.0/preview/scim/v2/Users/{id}",
        |f| on(f, identity::delete_user),
    ),
    route(
        "listServicePrincipals",
        "get",
        "/2.0/preview/scim/v2/ServicePrincipals",
        |f| on(f, identity::list_sps),
    ),
    route(
        "createServicePrincipal",
        "post",
        "/2.0/preview/scim/v2/ServicePrincipals",
        |f| on(f, identity::create_sp),
    ),
    route(
        "getServicePrincipal",
        "get",
        "/2.0/preview/scim/v2/ServicePrincipals/{id}",
        |f| on(f, identity::get_sp),
    ),
    route(
        "patchServicePrincipal",
        "patch",
        "/2.0/preview/scim/v2/ServicePrincipals/{id}",
        |f| on(f, identity::patch_sp),
    ),
    route(
        "deleteServicePrincipal",
        "delete",
        "/2.0/preview/scim/v2/ServicePrincipals/{id}",
        |f| on(f, identity::delete_sp),
    ),
    route(
        "listServicePrincipalSecrets",
        "get",
        "/1.0/lake/service-principals/{id}/secrets",
        |f| on(f, identity::list_secrets),
    ),
    route(
        "createServicePrincipalSecret",
        "post",
        "/1.0/lake/service-principals/{id}/secrets",
        |f| on(f, identity::create_secret),
    ),
    route(
        "deleteServicePrincipalSecret",
        "delete",
        "/1.0/lake/service-principals/{id}/secrets/{secret_id}",
        |f| on(f, identity::delete_secret),
    ),
    route("issueOAuthToken", "post", "/1.0/lake/oauth/token", |f| {
        on(f, identity::issue_token)
    }),
    route(
        "getRuleSet",
        "get",
        "/1.0/lake/access-control/rule-sets",
        |f| on(f, identity::get_rule_set),
    ),
    route(
        "updateRuleSet",
        "put",
        "/1.0/lake/access-control/rule-sets",
        |f| on(f, identity::update_rule_set),
    ),
    route(
        "listWorkspaceAssignments",
        "get",
        "/1.0/lake/workspaces/{id}/assignments",
        |f| on(f, workspace::list_assignments),
    ),
    route(
        "setWorkspaceAssignment",
        "put",
        "/1.0/lake/workspaces/{id}/assignments/{principal}",
        |f| on(f, workspace::set_assignment),
    ),
    route(
        "deleteWorkspaceAssignment",
        "delete",
        "/1.0/lake/workspaces/{id}/assignments/{principal}",
        |f| on(f, workspace::delete_assignment),
    ),
    route(
        "getObjectPermissions",
        "get",
        "/1.0/lake/permissions/{object_type}/{object_id}",
        |f| on(f, workspace::get_permissions),
    ),
    route(
        "setObjectPermissions",
        "put",
        "/1.0/lake/permissions/{object_type}/{object_id}",
        |f| on(f, workspace::set_permissions),
    ),
    route(
        "updateObjectPermissions",
        "patch",
        "/1.0/lake/permissions/{object_type}/{object_id}",
        |f| on(f, workspace::update_permissions),
    ),
    route(
        "getObjectPermissionLevels",
        "get",
        "/1.0/lake/permissions/{object_type}/{object_id}/permission-levels",
        |f| on(f, workspace::permission_levels),
    ),
    route(
        "listComputePolicies",
        "get",
        "/1.0/lake/compute-policies",
        |f| on(f, workspace::list_policies),
    ),
    route(
        "createComputePolicy",
        "post",
        "/1.0/lake/compute-policies",
        |f| on(f, workspace::create_policy),
    ),
    route(
        "updateComputePolicy",
        "patch",
        "/1.0/lake/compute-policies/{id}",
        |f| on(f, workspace::update_policy),
    ),
    route(
        "deleteComputePolicy",
        "delete",
        "/1.0/lake/compute-policies/{id}",
        |f| on(f, workspace::delete_policy),
    ),
    route("listSecretScopes", "get", "/1.0/lake/secret-scopes", |f| {
        on(f, workspace::list_scopes)
    }),
    route(
        "createSecretScope",
        "post",
        "/1.0/lake/secret-scopes",
        |f| on(f, workspace::create_scope),
    ),
    route(
        "deleteSecretScope",
        "delete",
        "/1.0/lake/secret-scopes/{id}",
        |f| on(f, workspace::delete_scope),
    ),
    route(
        "listSecrets",
        "get",
        "/1.0/lake/secret-scopes/{id}/secrets",
        |f| on(f, workspace::list_secrets),
    ),
    route("listTokens", "get", "/1.0/lake/tokens", |f| {
        on(f, identity::list_tokens)
    }),
    route("createToken", "post", "/1.0/lake/tokens", |f| {
        on(f, identity::create_token)
    }),
    route("revokeToken", "delete", "/1.0/lake/tokens/{id}", |f| {
        on(f, identity::revoke_token)
    }),
];
