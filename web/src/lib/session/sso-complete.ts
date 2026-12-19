// The end of a sign-in through the identity provider
// (architecture.yaml#web_app.auth): the ID token becomes a platform token
// (exchangeToken), the session lands on its console host - set here when
// that is this host, else handed over with a one-time code - and on the
// bare domain a user of several accounts picks one first
// (listSignInAccounts). Server-only; used by /auth/callback and
// /auth/choose-account.
import { ACCOUNT_AUDIENCE, exchangeToken, listSignInAccounts, STAFF_AUDIENCE, type AuthFailure, type PlatformToken } from "@/lib/api/auth";
import { normalHost, parseConsoleHost, type ConsoleHost, type ConsoleTarget } from "@/lib/hosts/console-host";
import { lookup, type AccountSession } from "@/lib/hosts/directory";
import type { HandoffSession } from "@/lib/hosts/handoff";
import { handoffUrl, isSameHost, landingHost, reloginUrl, signInLanding, type HostRequest, type Landing } from "@/lib/hosts/host-session";
import { nextWithinConsole } from "./console-routing";
import type { IdpTokens } from "./oidc";
import { safeNextPath } from "./request-guards";
import { ACCOUNT_PICKER_PATH, errorOf, FLOW_TTL_MS, PENDING_COOKIE, sealPending, type SignInError, type Start } from "./sso-flow";
import { ACCOUNT_COOKIE, jwtClaims, sealAccount, sealStaff, STAFF_COOKIE, type AccountSso, type StaffSso } from "./sso-session";

/**
 * The way to a session's console host when it is not this one: a handoff bound
 * to the browser when the sign-in started on that host (Start.bind), else a
 * fresh sign-in there (a bare-domain start).
 */
function toHost(req: HostRequest, start: Start, session: HandoffSession, landing: Landing, host: string): string {
  return start.bind && start.host === host ? handoffUrl(req, session, landing, start.bind) : reloginUrl(req, landing);
}

/** Where the browser goes next, and the cookie to set on this host first. */
export type Outcome = { ok: true; location: string; cookie?: { name: string; value: string } } | { ok: false; error: SignInError };

const fail = (error: SignInError): Outcome => ({ ok: false, error });

function subjectOf(token: string): string | null {
  const sub = jwtClaims(token)?.sub;
  return typeof sub === "string" && sub !== "" ? sub : null;
}

/** A staff member of the staff realm: a staff token, set on the platform host. */
export async function completeStaff(req: HostRequest, start: Start, tokens: IdpTokens): Promise<Outcome> {
  const t = await exchangeToken({ subject: tokens.idToken, type: "id_token", audience: STAFF_AUDIENCE });
  if (!t.ok) return fail(errorOf(t));
  const principal = subjectOf(t.token);
  if (!principal) return fail("sso");
  const target: ConsoleTarget = { kind: "platform" };
  const host = req.domain ? landingHost(req, target) : normalHost(req.requestHost);
  const session: StaffSso = { host, principal, token: t.token, exp: t.exp, refresh: tokens.refreshToken };
  const next = nextWithinConsole("platform", safeNextPath(start.next));
  if (!req.domain || isSameHost(req, target)) return { ok: true, location: next, cookie: { name: STAFF_COOKIE, value: sealStaff(session) } };
  return { ok: true, location: toHost(req, start, { kind: "staff", session }, { target, next }, host) };
}

type Signed = { token: PlatformToken; session: AccountSession };

/** A platform token of `account` and the session the directory knows it by (getCurrentPrincipal). */
async function signedIn(account: string, idToken: string, given?: PlatformToken): Promise<Signed | AuthFailure> {
  const token = given ?? (await exchangeToken({ subject: idToken, type: "id_token", account, audience: ACCOUNT_AUDIENCE }));
  if (!token.ok) return token;
  const sub = subjectOf(token.token) ?? "unknown";
  const base: AccountSession = { principal: sub, account, bearer: `Bearer ${token.token}` };
  const me = await lookup(base, true);
  if (!me.ok) return { ok: false, status: me.status, code: "", message: me.message };
  return { token, session: { ...base, principal: me.directory.name ?? sub } };
}

/** The session of a landing: re-scoped to the landing's workspace when it has one. */
async function landed(req: HostRequest, start: Start, signed: Signed, landing: Landing, refresh: string): Promise<Outcome> {
  let token = signed.token;
  if (landing.workspace) {
    const t = await exchangeToken({ subject: token.token, type: "access_token", workspace: landing.workspace, audience: ACCOUNT_AUDIENCE });
    if (!t.ok) return fail(errorOf(t));
    token = t;
  }
  const session: AccountSso = {
    host: landingHost(req, landing.target),
    principal: signed.session.principal,
    account: signed.session.account,
    workspace: landing.workspace ?? null,
    token: token.token,
    exp: token.exp,
    refresh,
  };
  if (!req.domain || isSameHost(req, landing.target)) {
    return { ok: true, location: landing.next, cookie: { name: ACCOUNT_COOKIE, value: sealAccount(session) } };
  }
  return { ok: true, location: toHost(req, start, { kind: "account", session }, landing, session.host) };
}

/** Signs in to `account` from the console host the sign-in started on. */
async function signInTo(req: HostRequest, start: Start, tokens: IdpTokens, account: string, given?: Signed): Promise<Outcome> {
  const signed = given ?? (await signedIn(account, tokens.idToken));
  if ("ok" in signed) return fail(errorOf(signed));
  if (!req.domain) {
    // One host: account level; the console re-scopes per workspace page (src/proxy.ts).
    const landing: Landing = { target: { kind: "account", account }, next: nextWithinConsole("account", safeNextPath(start.next)) };
    return landed(req, start, signed, landing, tokens.refreshToken);
  }
  const host = parseConsoleHost(start.host, req.domain);
  const result = await signInLanding(host, signed.session, { next: start.next });
  if (!result.ok) return fail(result.status === 403 && host.kind === "workspace" ? "no-workspace" : errorOf(result));
  return landed(req, start, signed, result.landing, tokens.refreshToken);
}

/** A workspace host names no account: the account among the user's whose directory holds that workspace for them. */
async function workspaceAccount(host: Extract<ConsoleHost, { kind: "workspace" }>, tokens: IdpTokens, names: string[]): Promise<{ account: string; signed: Signed } | null> {
  for (const account of names) {
    const signed = await signedIn(account, tokens.idToken);
    if ("ok" in signed) continue;
    const me = await lookup(signed.session);
    if (me.ok && me.directory.workspaces.some((w) => w.deployment_name === host.deployment)) return { account, signed };
  }
  return null;
}

/** An account-realm sign-in: straight to the start host's account, or through the account picker. */
export async function completeAccount(req: HostRequest, start: Start, tokens: IdpTokens): Promise<Outcome> {
  const host = parseConsoleHost(start.host, req.domain);
  if (host.kind === "account") return signInTo(req, start, tokens, host.account);
  const list = await listSignInAccounts(tokens.idToken);
  if (!list.ok) return fail(errorOf(list));
  const names = list.accounts.map((a) => a.name);
  if (names.length === 0) return fail("no-account");
  if (host.kind === "workspace") {
    const found = await workspaceAccount(host, tokens, names);
    return found ? signInTo(req, start, tokens, found.account, found.signed) : fail("no-workspace");
  }
  if (names.length === 1) return signInTo(req, start, tokens, names[0]!);
  const pending = sealPending({ idToken: tokens.idToken, refresh: tokens.refreshToken, accounts: list.accounts, start, exp: Date.now() + FLOW_TTL_MS });
  return { ok: true, location: ACCOUNT_PICKER_PATH, cookie: { name: PENDING_COOKIE, value: pending } };
}

/** The account picker's choice: the pending sign-in, to `account`. */
export function completeChoice(req: HostRequest, start: Start, tokens: IdpTokens, account: string): Promise<Outcome> {
  return signInTo(req, start, tokens, account);
}
