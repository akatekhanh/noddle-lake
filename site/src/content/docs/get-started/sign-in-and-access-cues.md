---
title: Sign in and access cues
description: Single sign-on for every console, the account picker, dev sign-in on a local stack, and how the console shows what you may do before you try.
---

Every console - platform, account and workspace - signs in through the identity provider's hosted login. The console never asks for or stores a password, and there is no persona or role picker. Once you are in, the console marks objects you can only browse and disables actions you lack the privilege for, with the reason.

## Sign in

The sign-in page shows one action, **Continue with SSO**. Where it sends you depends on the host you started from:

| You open | What happens |
| --- | --- |
| An account console host (`<account>.admin.<domain>`) | The account is known, so the login goes straight to that account's sign-in (its own identity provider when it has one). |
| A workspace host (`<deployment_name>.<domain>`) | You sign in, then the console picks the account whose directory holds that workspace. |
| The bare domain (`<domain>`) | You sign in first, then **Choose an account** lists the accounts whose directory holds your verified email. Pick one to land on its console host. |
| The platform host (`platform.<domain>`) | Staff only, through the separate staff identity provider. |

The account picker never lists accounts before you have signed in, and it shows only accounts where you are an active user, so account names cannot be enumerated. One person may belong to several accounts with one email; each account sees only its own principal.

After the identity provider answers, the console exchanges its token for a **platform token** of the chosen account (and workspace, on a workspace host). The platform token names the account and the principal only - never groups or roles - and lives at most 30 minutes; the console refreshes it in the background. Group membership and grants are read from the account's directory at every check, so a change applies on your next request, not at your next sign-in.

### Who can sign in

- A new account starts with one account admin, invited by email when the account is created.
- An account admin adds a user by email under **Account, Identity**; the identity provider emails an invitation. In an account with its own identity provider, users arrive by SCIM and sign in through it, and a sign-in by someone missing from the directory is refused.
- Deactivating or deleting a user refuses their next sign-in; tokens already issued expire within 30 minutes.
- Service principals never sign in interactively. They use OAuth client credentials (`POST /api/1.0/lake/oauth/token`).

A sign-in is refused when the account does not trust the token's issuer, the email is not verified, the user is inactive or not in the account's directory, or the identity provider's subject is already bound to another principal. The first accepted sign-in binds that subject to your principal for good, so a renamed or reused email cannot take over someone else's principal.

### Moving between consoles

Each console has its own host and its own session cookie. Moving between hosts of one account - from the account console to a workspace, or with the workspace switcher - hands the session over with a one-time code valid for 60 seconds. Switching workspace re-exchanges your platform token for the new workspace. **Sign out** clears the current host's session and ends the identity provider session.

### Through the API

The console's exchange is a public operation; scripts that already hold an identity-provider ID token can use it too:

```sh
curl -s -X POST http://localhost:8480/api/1.0/unity-control/auth/tokens \
  -d grant_type=urn:ietf:params:oauth:grant-type:token-exchange \
  -d subject_token_type=urn:ietf:params:oauth:token-type:id_token \
  --data-urlencode "subject_token=$ID_TOKEN" \
  -d account=acme -d workspace=analytics
```

The answer is `{access_token, issued_token_type, token_type: "Bearer", expires_in}`. Pass `subject_token_type=urn:ietf:params:oauth:token-type:access_token` with a platform token to re-scope it to another workspace of the same account. `POST /api/1.0/unity-control/auth/accounts` with an `id_token` returns the accounts the picker shows.

### On a local stack

The dev stack runs the same flow against its own Keycloak on `http://localhost:8470`. `dev/seed-personas.sh` creates each dev persona as an identity-provider user (`<persona>@<account>.lake.example`, password `LAKE_DEV_PERSONA_PASSWORD` from `.env`) and prints the emails; sign in with one of them. See the [quickstart](/get-started/quickstart-local-stack/#dev-personas).

Static development tokens (`dev:<name>`) remain for tests and scripts against a metastore on a loopback address with `LAKE_DEV_AUTH` set. The console offers a static dev sign-in form under the SSO action only when it is started with `LAKE_WEB_DEV_SIGN_IN=1`. Neither is ever deployable.

## Access cues in the console

The console shows what you may do before you try. The API stays the authority - the cues only mirror its answers.

- **Objects you cannot see are not listed.** An object you may not even browse is answered `NOT_FOUND` and left out of lists, search and the SQL editor's schema browser.
- **Browse-only objects are muted.** An object you see through `BROWSE` only is listed muted with a lock and a **Browse only** cue. Its data actions - sample data, **Query**, insert into the SQL editor - are shown disabled, never hidden.
- **Disabled actions say why.** An action you lack the privilege for is disabled with a tooltip naming the missing privilege and the securable, for example `MODIFY on main.sales.orders`. The console reads your effective permissions on the object to decide. A `PERMISSION_DENIED` answer is shown as the same cue, not as a raw error.
- **Your access.** Table, volume, function and model pages show a **Your access** row with your effective privileges on that object, and gate their actions (delete, versions, aliases) with the reason.
- **The SQL editor lints as you type.** A table it cannot resolve for you, and one you lack `SELECT` on, are marked before you run the statement, with the privilege to ask for. When the gateway refuses a statement, the error names the table and privilege; the editor shows those.
- **AI actions follow the same rule.** The SQL assistant, **Draft descriptions**, **Suggest a chart** and a Q&A space's question box are shown disabled with the reason when there is no default endpoint or you lack `CAN_QUERY` on it.

To get access, ask the object's owner or anyone with `MANAGE` on it for the privilege the cue names.

## Next steps

- [Tour of the web console](/get-started/tour-of-the-web-console/) - the three consoles and their areas.
- [Users, groups and service principals](/guides/admin/users-groups-and-service-principals/) - inviting users and SCIM.
- [Privileges and ownership](/guides/governance/privileges-and-ownership/) - what each privilege allows.
- [Authentication](/develop/authentication/) - tokens for scripts and engines.
