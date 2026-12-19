---
title: Authentication
description: Platform tokens from single sign-on, development tokens for local scripts, job tokens and data tokens.
---

Every call carries a bearer token. A token identifies a principal - and, for the API, the calling workspace - and nothing else: groups, roles and grants are looked up at check time (P-AUTHZ-03).

## Platform tokens

People sign in through the identity provider (ADR-016, decided); the console exchanges the identity provider's token for a **platform token** of one account and workspace at `POST /api/1.0/unity-control/auth/tokens` and sends it as `Bearer <platform token>`. A platform token names the account and principal only, never groups or roles, and lives at most 30 minutes. Service principals get one with OAuth client credentials (`POST /api/1.0/lake/oauth/token`); scripts can also use a personal access token from **Settings, Tokens**. See [Sign in and access cues](/get-started/sign-in-and-access-cues/#through-the-api) for the exchange.

:::caution[Development tokens are local only]
The static tokens below work only against a metastore with `LAKE_DEV_AUTH=1`, which refuses to start unless `LAKE_LISTEN` is a loopback address. They are for tests and scripts on a local stack and are never deployable.
:::

## Platform tokens in development

| Token | Principal | Caller | Workspace |
| --- | --- | --- | --- |
| `dev:<name>` | `<name>` | external engine | `default` |
| `dev:<name>@<workspace>` | `<name>` | external engine | `<workspace>` |
| `devjob:<name>` | `<name>` | platform job worker (internal) | `default` |
| `devjob:<name>@<workspace>` | `<name>` | platform job worker (internal) | `<workspace>` |

```sh
curl -s http://127.0.0.1:8480/api/2.1/unity-catalog/catalogs -H 'Authorization: Bearer dev:alice'
```

### Accounts in tokens (phase 5, in progress)

From phase 5 (ADR-024) a token names the account too. Until the multi-account metastore ships, a token without an account part keeps working and means the development account the local stack seeds.

| Token | Principal | Account | Workspace |
| --- | --- | --- | --- |
| `dev:<name>@<account>/` | `<name>` | `<account>` | the account's default workspace (the account console's calls) |
| `dev:<name>@<account>/<workspace>` | `<name>` | `<account>` | `<workspace>` |

The web console uses these only through its static dev sign-in form, offered with `LAKE_WEB_DEV_SIGN_IN=1`. Platform staff use a separate token kind for the platform API only, and a BYOC deployment uses its own deployment token to pull its record and report health; neither is accepted anywhere else.

Names need no provisioning. `<workspace>` is a workspace name; an unknown one is `UNAUTHENTICATED`, as is a missing or malformed token. Admin rights come from `LAKE_METASTORE_ADMINS` and `LAKE_ACCOUNT_ADMINS`, not from the token.

**External or internal** matters for one rule: an external engine needs `EXTERNAL USE SCHEMA` before it receives storage credentials; a platform job worker acting for a principal does not. Use `dev:` for your own tools and `devjob:` only to imitate a job.

## Job tokens

When an agent claims a job, the scheduler issues a catalog token for that job, presented as `Bearer job:<token>`. It is an HMAC-SHA256 under `LAKE_TOKEN_KEY` over the claims `{sub, acc, ws, job, exp}`: the run-as principal, account, workspace, job id and expiry (one hour by default, `LAKE_JOB_TOKEN_TTL_SECS`). The worker acts as an internal caller for that principal in that workspace until the token expires. You never create one by hand.

## Data tokens

The query gateway accepts only data tokens, from `POST /api/1.0/lake/data-tokens`:

```sh
curl -s -X POST http://127.0.0.1:8480/api/1.0/lake/data-tokens \
  -H 'Authorization: Bearer dev:alice' -H 'Content-Type: application/json' -d '{"ttl_seconds": 600}' | jq
```

The response holds `token`, `expires_at` (epoch ms) and `gateway_url`. A data token is bound to the caller and the calling workspace, lives at most 15 minutes, and is signed with `LAKE_DATA_TOKEN_KEY`, which the metastore and the gateway share. Its format is specified in the [DataToken schema](/reference/generated/rest-api/#datatoken-schema).

### Calling the gateway from a browser

A dashboard calls the gateway directly, from another origin than the gateway's. The gateway answers CORS only for the origins listed in `LAKE_GATEWAY_ALLOWED_ORIGINS`, comma-separated, such as `https://app.example.com,http://localhost:5173`. Leave it empty and the gateway sends no CORS headers, so browsers on other origins cannot read its responses.

- A preflight (`OPTIONS`) from a listed origin, asking for `POST` with at most the `Authorization` and `Content-Type` headers, gets `204` with `Access-Control-Allow-Origin` set to that origin and a 10-minute `Access-Control-Max-Age`. Any other preflight gets `403` and no CORS headers.
- A `POST` from a listed origin gets `Access-Control-Allow-Origin` set to that origin; every cross-origin response carries `Vary: Origin`.
- There is no wildcard and no credentials mode: the data token travels in the `Authorization` header, never in a cookie. The gateway refuses to start when an entry is `*`, has a path, or is not `http://` or `https://`.

## After ADR-016

The recommended design: users sign in with the customer's identity provider; its OIDC token is exchanged for a platform token, as Unity Catalog's `/auth/tokens` does; users and groups are provisioned by SCIM; service principals get OAuth client credentials from the same token service. The calling workspace will still travel in the token, because catalog bindings depend on it. This is a recommendation until the decision is made.

## Next steps

- [Unity Catalog API](/develop/unity-catalog-api/) - make your first calls.
- [Users, groups and service principals](/guides/admin/users-groups-and-service-principals/) - identities behind the tokens.
- [REST API: tokens](/reference/generated/rest-api/#tokens) - the token schemes as specified.
