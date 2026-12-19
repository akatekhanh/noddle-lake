// Which console a path belongs to, which session kind it needs, and the
// Authorization header of an /api request (architecture.yaml web_app.auth).
// Pure functions so src/proxy.ts stays small and the rules are unit tested.
import {
  formatDevToken,
  formatPlatformToken,
  parseWorkspaceHeader,
  type DevSession,
  type PlatformSession,
} from "./dev-token";

export const SIGN_IN_PATH = "/sign-in";
export const PLATFORM_ROOT = "/platform";
export const PLATFORM_SIGN_IN_PATH = "/platform/sign-in";
/** The account picker after a sign-in on the bare domain by a user of several accounts. */
export const ACCOUNT_PICKER_PATH = "/sign-in/accounts";

const PLATFORM_API = "/api/1.0/platform";

function under(pathname: string, root: string): boolean {
  return pathname === root || pathname.startsWith(`${root}/`);
}

/** The platform console's pages (its sign-in page included). */
export function isPlatformPage(pathname: string): boolean {
  return under(pathname, PLATFORM_ROOT);
}

/** Operations of the platform API: they take the platform session's token and nothing else. */
export function isPlatformApi(pathname: string): boolean {
  return under(pathname, PLATFORM_API);
}

export type Sessions = { account: DevSession | null; platform: PlatformSession | null };

/**
 * The Authorization header value for an /api request, or null to send none
 * (the metastore then answers UNAUTHENTICATED). Platform operations get the
 * platform token only; every other operation the account token only, so a
 * session of one kind is never accepted by the other kind's console.
 * Throws when the workspace header is malformed.
 */
export function authorizationFor(pathname: string, sessions: Sessions, workspaceHeader: string | null): string | null {
  if (isPlatformApi(pathname)) {
    return sessions.platform ? `Bearer ${formatPlatformToken(sessions.platform)}` : null;
  }
  const workspace = parseWorkspaceHeader(workspaceHeader);
  return sessions.account ? `Bearer ${formatDevToken(sessions.account, workspace)}` : null;
}

/**
 * Where a page request without the session its console needs goes: the
 * matching sign-in with `next`, or null when the page may render. "/" with
 * only a platform session opens the platform console.
 */
export function signInRedirect(pathname: string, search: string, sessions: Sessions): string | null {
  if (pathname === PLATFORM_SIGN_IN_PATH) return null;
  const next = `${pathname}${search}`;
  if (isPlatformPage(pathname)) {
    return sessions.platform ? null : `${PLATFORM_SIGN_IN_PATH}?next=${encodeURIComponent(next)}`;
  }
  if (sessions.account) return null;
  if (pathname === "/") return sessions.platform ? PLATFORM_ROOT : SIGN_IN_PATH;
  return `${SIGN_IN_PATH}?next=${encodeURIComponent(next)}`;
}

/** Post-sign-in target that stays inside the console signed in to: `next` when it does, else the console root. */
export function nextWithinConsole(kind: "account" | "platform", next: string): string {
  const platform = isPlatformPage(next.split(/[?#]/)[0] ?? "");
  if (kind === "platform") return platform && !next.startsWith(PLATFORM_SIGN_IN_PATH) ? next : PLATFORM_ROOT;
  return platform ? "/" : next;
}
