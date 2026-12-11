// Development sign-in (ADR-016 default: static development tokens only).
// The session cookie (HttpOnly, read only by the Next server) holds the
// principal name. The calling workspace is not part of the session: the
// workspace console sends the workspace from its URL in the
// X-Lake-Workspace header, and src/proxy.ts folds both into
// `Bearer dev:<name>[@<workspace>]` on the /api rewrite.
export const SESSION_COOKIE = "lake_dev_principal";
export const WORKSPACE_HEADER = "x-lake-workspace";
/** Header value meaning "account level" (no workspace suffix). */
export const ACCOUNT_LEVEL = "-";

export type DevSession = { principal: string };

const NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;

export function isValidName(value: string): boolean {
  return NAME.test(value);
}

export function formatDevToken(principal: string, workspace: string | null): string {
  return workspace ? `dev:${principal}@${workspace}` : `dev:${principal}`;
}

/** The principal stored in the cookie, or null when absent or malformed. */
export function parsePrincipal(value: string | undefined | null): string | null {
  return value && isValidName(value) ? value : null;
}

/** The workspace header as sent by the browser: a name, or null for account level. Throws when malformed. */
export function parseWorkspaceHeader(value: string | null): string | null {
  if (value === null || value === "" || value === ACCOUNT_LEVEL) return null;
  if (!isValidName(value)) throw new Error("invalid workspace header");
  return value;
}
