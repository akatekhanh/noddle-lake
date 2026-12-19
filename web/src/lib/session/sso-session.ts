// The sessions of a sign-in through the identity provider
// (architecture.yaml#web_app.auth.session): host-only HttpOnly cookies,
// sealed (AES-GCM, src/lib/session/seal.ts), holding the platform token and
// the IdP refresh token. The browser never reads them; src/proxy.ts sends
// `Bearer <platform token>`.
//
// - the account session (ACCOUNT_COOKIE): account and workspace consoles;
//   `workspace` is the workspace its token was issued for (null: the
//   account's default workspace, i.e. account level).
// - the staff session (STAFF_COOKIE): the platform console only.
//
// Each session is bound to the host it was set on (`host`): a sealed value
// copied to another host does not open there.
import { seal, unseal } from "./seal";

export const ACCOUNT_COOKIE = "lake_session";
export const STAFF_COOKIE = "lake_platform_session";

/** What every identity-provider session holds: the platform token, its expiry (epoch ms) and the IdP refresh token. */
export type SsoTokens = { token: string; exp: number; refresh: string };

export type AccountSso = SsoTokens & { host: string; principal: string; account: string; workspace: string | null };
export type StaffSso = SsoTokens & { host: string; principal: string };

const text = (v: unknown): v is string => typeof v === "string" && v !== "";

function tokensOf(v: Record<string, unknown>): boolean {
  return text(v.token) && text(v.refresh) && typeof v.exp === "number" && text(v.host) && text(v.principal);
}

export function isAccountSso(v: unknown): v is AccountSso {
  if (typeof v !== "object" || v === null) return false;
  const r = v as Record<string, unknown>;
  return tokensOf(r) && text(r.account) && (r.workspace === null || text(r.workspace));
}

export function isStaffSso(v: unknown): v is StaffSso {
  return typeof v === "object" && v !== null && tokensOf(v as Record<string, unknown>);
}

export function sealAccount(s: AccountSso): string {
  return seal("session:account", s);
}

export function sealStaff(s: StaffSso): string {
  return seal("session:staff", s);
}

/** The account session of a cookie value, when it opens and belongs to `host` (normalised). */
export function openAccount(raw: string | undefined | null, host: string): AccountSso | null {
  const v = unseal("session:account", raw);
  return isAccountSso(v) && v.host === host ? v : null;
}

export function openStaff(raw: string | undefined | null, host: string): StaffSso | null {
  const v = unseal("session:staff", raw);
  return isStaffSso(v) && v.host === host ? v : null;
}

/** The static dev-token form and dev cookies (LAKE_WEB_DEV_SIGN_IN=1; never in a deployment). */
export function devSignInEnabled(): boolean {
  return process.env.LAKE_WEB_DEV_SIGN_IN === "1";
}

/** The payload claims of a compact JWS, unverified (the metastore verifies tokens; this only reads `sub` and `exp`). */
export function jwtClaims(raw: string): Record<string, unknown> | null {
  const part = raw.split(".")[1];
  if (!part) return null;
  try {
    const v = JSON.parse(Buffer.from(part, "base64url").toString("utf8")) as unknown;
    return typeof v === "object" && v !== null ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}
