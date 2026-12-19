// The platform tokens of an identity-provider session over time
// (architecture.yaml#web_app.auth.session): refreshed before they expire
// (IdP refresh token -> new ID token -> exchangeToken again), and re-scoped
// to another workspace when a page of the console calls as one (exchangeToken
// with the platform token as subject). Server-only; used by src/proxy.ts and
// the /auth route handlers.
import { ACCOUNT_AUDIENCE, exchangeToken, STAFF_AUDIENCE, type AuthFailure } from "@/lib/api/auth";
import { OidcError, oidcClient, refreshTokens, type Realm } from "./oidc";
import type { AccountSso, SsoTokens, StaffSso } from "./sso-session";

/** A platform token is refreshed this long before it expires. */
export const REFRESH_MARGIN_MS = 120_000;

export function needsRefresh(s: SsoTokens, now: number = Date.now()): boolean {
  return s.exp - now < REFRESH_MARGIN_MS;
}

/** A new ID token, then a platform token from it; null when either refuses (the session is over). */
async function renew(realm: Realm, refresh: string, exchange: (idToken: string) => Promise<{ ok: true; token: string; exp: number } | AuthFailure>) {
  const client = oidcClient(realm);
  if (!client) return null;
  let idp;
  try {
    idp = await refreshTokens(client, refresh);
  } catch (error) {
    if (error instanceof OidcError && error.kind === "unavailable") throw error;
    return null;
  }
  const t = await exchange(idp.idToken);
  if (!t.ok) {
    if (t.status >= 500) throw new OidcError("unavailable", t.message);
    return null;
  }
  return { token: t.token, exp: t.exp, refresh: idp.refreshToken };
}

// Concurrent requests of one session share one refresh.
const INFLIGHT = Symbol.for("noddle-lake.web.sso-refresh");

function inflight(): Map<string, Promise<unknown>> {
  const holder = globalThis as typeof globalThis & { [INFLIGHT]?: Map<string, Promise<unknown>> };
  holder[INFLIGHT] ??= new Map();
  return holder[INFLIGHT];
}

function once<T>(key: string, run: () => Promise<T>): Promise<T> {
  const running = inflight().get(key) as Promise<T> | undefined;
  if (running) return running;
  const p = run().finally(() => inflight().delete(key));
  inflight().set(key, p);
  return p;
}

/** The account session with a fresh platform token, or null when it cannot be renewed. Throws OidcError("unavailable"). */
export function refreshAccount(s: AccountSso): Promise<AccountSso | null> {
  return once(`a:${s.refresh}`, async () => {
    const t = await renew("accounts", s.refresh, (idToken) =>
      exchangeToken({ subject: idToken, type: "id_token", account: s.account, workspace: s.workspace }),
    );
    return t ? { ...s, ...t } : null;
  });
}

export function refreshStaff(s: StaffSso): Promise<StaffSso | null> {
  return once(`s:${s.refresh}`, async () => {
    const t = await renew("staff", s.refresh, (idToken) => exchangeToken({ subject: idToken, type: "id_token", audience: STAFF_AUDIENCE }));
    return t ? { ...s, ...t } : null;
  });
}

// Re-scoped tokens, per session token and workspace, until shortly before they expire.
const SCOPED = Symbol.for("noddle-lake.web.sso-scoped");
type Scoped = { token: string; exp: number };

function scoped(): Map<string, Scoped> {
  const holder = globalThis as typeof globalThis & { [SCOPED]?: Map<string, Scoped> };
  holder[SCOPED] ??= new Map();
  return holder[SCOPED];
}

function sweep(now: number) {
  for (const [k, v] of scoped()) if (v.exp - now < REFRESH_MARGIN_MS) scoped().delete(k);
}

/**
 * The platform token to call as `workspace` (null: account level, the
 * account's default workspace): the session's own when it was issued for
 * it, else one re-scoped by exchangeToken (PERMISSION_DENIED when the
 * principal is not a member there).
 */
export async function workspaceToken(s: AccountSso, workspace: string | null, now: number = Date.now()): Promise<{ ok: true; token: string } | AuthFailure> {
  if (workspace === s.workspace) return { ok: true, token: s.token };
  const key = `${s.token.slice(-43)}|${workspace ?? ""}`;
  const hit = scoped().get(key);
  if (hit && hit.exp - now >= REFRESH_MARGIN_MS) return { ok: true, token: hit.token };
  sweep(now);
  const t = await once(`w:${key}`, () => exchangeToken({ subject: s.token, type: "access_token", workspace, audience: ACCOUNT_AUDIENCE }));
  if (!t.ok) return t;
  // Never past the session token's own expiry: a refresh replaces the session token and its cache key.
  const exp = Math.min(t.exp, s.exp);
  scoped().set(key, { token: t.token, exp });
  return { ok: true, token: t.token };
}
