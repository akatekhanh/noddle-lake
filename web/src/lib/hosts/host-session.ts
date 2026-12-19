// Server side of signing in and moving between console hosts
// (architecture.yaml#web_app.hosts): where a session lands, and the
// one-time handoff URL that carries it to a host other than the request's.
// Used by the /auth/session, /auth/go and /auth/handoff route handlers.
import type { NextRequest } from "next/server";
import { safeNextPath } from "@/lib/session/request-guards";
import { normalHost, parseConsoleHost, splitHost, targetHost, webDomain, type ConsoleHost, type ConsoleTarget } from "./console-host";
import { findWorkspace, lookup, type AccountSession } from "./directory";
import { mintHandoff, type HandoffSession } from "./handoff";
import { HANDOFF_PATH, workspaceOfPath } from "./host-routing";

export type HostRequest = { host: ConsoleHost; domain: string | null; requestHost: string; protocol: string };

export function hostRequest(request: NextRequest): HostRequest {
  const domain = webDomain();
  const requestHost = request.headers.get("host") ?? request.nextUrl.host;
  return { host: parseConsoleHost(requestHost, domain), domain, requestHost, protocol: request.nextUrl.protocol };
}

/** The dev bootstrap account (LAKE_ACCOUNT_NAME, as the metastore reads it): what an account-less session names. */
export function bootstrapAccount(): string {
  return process.env.LAKE_ACCOUNT_NAME ?? "dev";
}

/** Where a session goes: a console host and a path there (`workspace`: the workspace's name on a workspace host). */
export type Landing = { target: ConsoleTarget; next: string; workspace?: string };
export type LandingResult = { ok: true; landing: Landing } | { ok: false; status: number; message: string };

const fail = (status: number, message: string): LandingResult => ({ ok: false, status, message });

/** Hints of the sign-in form: a dev user's workspace or console, and the page it was opened for. */
export type SignInHints = { workspace?: string; console?: "account"; next: string };

async function workspaceLanding(session: AccountSession, name: string, next: string): Promise<LandingResult> {
  const found = await findWorkspace(session, (w) => w.name === name);
  if (!found) return fail(403, `PERMISSION_DENIED: ${session.principal} is not a member of workspace ${name} in account ${session.account}.`);
  const path = workspaceOfPath(next) === name ? next : `/w/${encodeURIComponent(name)}`;
  return { ok: true, landing: { target: { kind: "workspace", deployment: found.deployment_name }, next: path, workspace: found.name } };
}

/**
 * The landing of a sign-in on `host`: a workspace host signs into its own
 * workspace; elsewhere a dev user's workspace or the page asked for decides,
 * then the account console for account admins and the first workspace for
 * everyone else. Fails when /me refuses the session (unknown account) or
 * the workspace is not the principal's.
 */
export async function signInLanding(host: ConsoleHost, session: AccountSession, hints: SignInHints): Promise<LandingResult> {
  const me = await lookup(session, true);
  if (!me.ok) return fail(me.status === 503 ? 503 : 400, `Could not sign in as ${session.principal} in account ${session.account}: ${me.message}`);
  const next = safeNextPath(hints.next);
  const account: Landing = { target: { kind: "account", account: session.account }, next };
  if (host.kind === "workspace") {
    const own = me.directory.workspaces.find((w) => w.deployment_name === host.deployment);
    if (!own) return fail(403, `PERMISSION_DENIED: this workspace is not one of ${session.principal}'s in account ${session.account}.`);
    return { ok: true, landing: { target: { kind: "workspace", deployment: own.deployment_name }, next, workspace: own.name } };
  }
  if (hints.workspace) return workspaceLanding(session, hints.workspace, next);
  if (hints.console === "account" || host.kind === "account") return { ok: true, landing: account };
  const asked = workspaceOfPath(next);
  if (asked !== null) return workspaceLanding(session, asked, next);
  if (next.startsWith("/account") || me.directory.account_admin) return { ok: true, landing: account };
  const first = me.directory.workspaces[0];
  return first ? workspaceLanding(session, first.name, "/") : { ok: true, landing: { ...account, next: "/" } };
}

/** True when `target` is the request's own host. */
export function isSameHost(req: HostRequest, target: ConsoleTarget): boolean {
  return req.domain !== null && normalHost(req.requestHost) === normalHost(targetHost(target, req.domain, portOf(req)));
}

function portOf(req: HostRequest): string {
  return splitHost(req.requestHost).port;
}

/** The normalised host a landing's session is set on (the console host under LAKE_WEB_DOMAIN). */
export function landingHost(req: HostRequest, target: ConsoleTarget): string {
  if (!req.domain) return normalHost(req.requestHost);
  return normalHost(targetHost(target, req.domain, portOf(req)));
}

/**
 * `<target origin>/auth/handoff?code=...`: the session, sealed for the
 * target host, valid 60 s, single use. `session` is built for that host
 * (an identity-provider session names it in `host`).
 */
export function handoffUrl(req: HostRequest, session: HandoffSession, landing: Landing, bind?: string): string {
  if (!req.domain) throw new Error("handoff needs LAKE_WEB_DOMAIN");
  const host = targetHost(landing.target, req.domain, portOf(req));
  const code = mintHandoff({ host: normalHost(host), next: landing.next, session, ...(bind ? { bind } : {}) });
  return `${req.protocol}//${host}${HANDOFF_PATH}?code=${encodeURIComponent(code)}`;
}

/** A dev session as a handoff carries it. */
export function devHandoff(session: AccountSession): HandoffSession {
  return { kind: "dev", principal: session.principal, account: session.account };
}

/**
 * `<target origin>/auth/login?next=...`: a sign-in that ends on a host other
 * than the one it started on restarts there. The identity provider still
 * holds the session, so it answers at once, and the new sign-in is bound to
 * the browser on that host (Start.bind) instead of carrying the session over.
 */
export function reloginUrl(req: HostRequest, landing: Landing): string {
  if (!req.domain) throw new Error("relogin needs LAKE_WEB_DOMAIN");
  const host = targetHost(landing.target, req.domain, portOf(req));
  return `${req.protocol}//${host}/auth/login?next=${encodeURIComponent(safeNextPath(landing.next))}`;
}
