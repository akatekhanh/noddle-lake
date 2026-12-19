// Static development tokens (ADR-016: tests and scripts on a loopback
// metastore with LAKE_DEV_AUTH). The console reads these cookies only with
// LAKE_WEB_DEV_SIGN_IN=1; every console signs in through the identity
// provider otherwise (src/lib/session/sso-session.ts). The names below are
// also the shared rules of principal and account names.
//
// Two session kinds, each in its own HttpOnly cookie read only by the Next
// server (architecture.yaml web_app.auth):
// - the account session (SESSION_COOKIE) holds the principal and, from
//   phase 5 (ADR-024), the account it signed in to. The account and
//   workspace consoles use it. The calling workspace is not part of the
//   session: the workspace console sends the workspace from its URL in the
//   X-Lake-Workspace header, and src/proxy.ts folds everything into
//   `Bearer dev:<name>@<account>/<workspace>` (`@<account>/` at account
//   level). A session without an account keeps the pre-phase-5 shapes
//   `dev:<name>[@<workspace>]`, which name the dev bootstrap account.
// - the platform session (PLATFORM_COOKIE) holds a platform admin's name
//   and becomes `Bearer devplatform:<name>`, sent only on /api/1.0/platform/*.
// Neither cookie is ever turned into the other kind's token.
export const SESSION_COOKIE = "lake_dev_principal";
export const PLATFORM_COOKIE = "lake_dev_platform";
export const WORKSPACE_HEADER = "x-lake-workspace";
/** Header value meaning "account level" (no workspace suffix). */
export const ACCOUNT_LEVEL = "-";

/** The account session: a principal, and the account it signed in to (null: the dev bootstrap account). */
export type DevSession = { principal: string; account: string | null };

/** The platform session: a platform admin (business-spec admin_scopes.platform). */
export type PlatformSession = { principal: string };

const NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
/** createAccount: lowercase letters, digits and hyphens (openapi CreateAccount.name). */
const ACCOUNT_NAME = /^[a-z0-9][a-z0-9-]{0,62}$/;

export function isValidName(value: string): boolean {
  return NAME.test(value);
}

export function isValidAccountName(value: string): boolean {
  return ACCOUNT_NAME.test(value);
}

/** Bearer token value of an account-session request; `workspace` null means account level. */
export function formatDevToken(session: DevSession, workspace: string | null): string {
  if (session.account) return `dev:${session.principal}@${session.account}/${workspace ?? ""}`;
  return workspace ? `dev:${session.principal}@${workspace}` : `dev:${session.principal}`;
}

export function formatPlatformToken(session: PlatformSession): string {
  return `devplatform:${session.principal}`;
}

/** Cookie value of an account session: `<principal>` or `<principal>@<account>`. */
export function encodeSession(session: DevSession): string {
  return session.account ? `${session.principal}@${session.account}` : session.principal;
}

/** The account session stored in the cookie, or null when absent or malformed. */
export function parseSession(value: string | undefined | null): DevSession | null {
  if (!value) return null;
  const at = value.indexOf("@");
  const principal = at < 0 ? value : value.slice(0, at);
  const account = at < 0 ? null : value.slice(at + 1);
  if (!isValidName(principal)) return null;
  if (account !== null && !isValidAccountName(account)) return null;
  return { principal, account };
}

/** The platform session stored in its cookie, or null when absent or malformed. */
export function parsePlatformSession(value: string | undefined | null): PlatformSession | null {
  return value && isValidName(value) ? { principal: value } : null;
}

/** The workspace header as sent by the browser: a name, or null for account level. Throws when malformed. */
export function parseWorkspaceHeader(value: string | null): string | null {
  if (value === null || value === "" || value === ACCOUNT_LEVEL) return null;
  if (!isValidName(value)) throw new Error("invalid workspace header");
  return value;
}
