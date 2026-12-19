import { cookies, headers } from "next/headers";
import { normalHost } from "@/lib/hosts/console-host";
import { parsePlatformSession, parseSession, PLATFORM_COOKIE, SESSION_COOKIE, type DevSession, type PlatformSession } from "./dev-token";
import { ACCOUNT_COOKIE, devSignInEnabled, openAccount, openStaff, STAFF_COOKIE } from "./sso-session";

// Who is signed in, for server components and route handlers: the
// identity-provider session of this host (sealed cookie), else - only with
// LAKE_WEB_DEV_SIGN_IN=1 - a dev session. Names only; tokens stay in the
// cookie and src/proxy.ts sends them.

async function requestHost(): Promise<string> {
  return normalHost((await headers()).get("host"));
}

/** Reads the account session (principal and account) in a server component or route handler. */
export async function readSession(): Promise<DevSession | null> {
  const store = await cookies();
  const sso = openAccount(store.get(ACCOUNT_COOKIE)?.value, await requestHost());
  if (sso) return { principal: sso.principal, account: sso.account };
  return devSignInEnabled() ? parseSession(store.get(SESSION_COOKIE)?.value) : null;
}

/** Reads the platform session; the account and workspace consoles never call this. */
export async function readPlatformSession(): Promise<PlatformSession | null> {
  const store = await cookies();
  const sso = openStaff(store.get(STAFF_COOKIE)?.value, await requestHost());
  if (sso) return { principal: sso.principal };
  return devSignInEnabled() ? parsePlatformSession(store.get(PLATFORM_COOKIE)?.value) : null;
}
