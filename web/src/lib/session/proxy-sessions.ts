// The sessions src/proxy.ts sees on one request (architecture.yaml
// #web_app.auth.session): this host's identity-provider sessions, opened
// from their sealed cookies and refreshed when their platform token is about
// to expire, and - only with LAKE_WEB_DEV_SIGN_IN=1 - the static dev
// sessions. A session the identity provider no longer renews ends here
// (its cookie is cleared); one it cannot renew right now (unreachable) is
// kept while its token is still valid.
import { parsePlatformSession, parseSession, PLATFORM_COOKIE, SESSION_COOKIE, type DevSession, type PlatformSession } from "./dev-token";
import { OidcError } from "./oidc";
import { ACCOUNT_COOKIE, devSignInEnabled, openAccount, openStaff, STAFF_COOKIE, type AccountSso, type SsoTokens, type StaffSso } from "./sso-session";
import { needsRefresh, refreshAccount, refreshStaff } from "./sso-tokens";

export type States = {
  account: AccountSso | null;
  staff: StaffSso | null;
  dev: DevSession | null;
  devPlatform: PlatformSession | null;
};

/** A cookie to rewrite (`session`) or clear (null) on the response. */
export type CookieUpdate = { kind: "account"; session: AccountSso | null } | { kind: "staff"; session: StaffSso | null };

type CookieSource = { get(name: string): { value: string } | undefined };

/** The session after a refresh when due: [session to use, its new value to store (undefined: unchanged)]. */
async function renewed<T extends SsoTokens>(s: T | null, refresh: (s: T) => Promise<T | null>, now: number): Promise<[T | null, T | null | undefined]> {
  if (!s || !needsRefresh(s, now)) return [s, undefined];
  try {
    const next = await refresh(s);
    return [next, next];
  } catch (error) {
    if (!(error instanceof OidcError)) throw error;
    // The identity provider or the metastore is unreachable: keep the session while its token lasts.
    return [s.exp > now ? s : null, undefined];
  }
}

export async function readStates(cookies: CookieSource, host: string, now: number = Date.now()): Promise<{ states: States; updates: CookieUpdate[] }> {
  const dev = devSignInEnabled();
  const [account, accountUpdate] = await renewed(openAccount(cookies.get(ACCOUNT_COOKIE)?.value, host), refreshAccount, now);
  const [staff, staffUpdate] = await renewed(openStaff(cookies.get(STAFF_COOKIE)?.value, host), refreshStaff, now);
  const updates: CookieUpdate[] = [];
  if (accountUpdate !== undefined) updates.push({ kind: "account", session: accountUpdate });
  if (staffUpdate !== undefined) updates.push({ kind: "staff", session: staffUpdate });
  return {
    states: {
      account,
      staff,
      dev: dev && !account ? parseSession(cookies.get(SESSION_COOKIE)?.value) : null,
      devPlatform: dev && !staff ? parsePlatformSession(cookies.get(PLATFORM_COOKIE)?.value) : null,
    },
    updates,
  };
}
