import { NextResponse, type NextRequest } from "next/server";
import type { AuthFailure } from "@/lib/api/auth";
import { normalHost, onRequestHost, parseConsoleHost, targetOrigin, webDomain, type ConsoleHost } from "@/lib/hosts/console-host";
import { findWorkspace, type AccountSession } from "@/lib/hosts/directory";
import { routePage, type PageAction } from "@/lib/hosts/host-routing";
import { ACCOUNT_PICKER_PATH, authorizationFor, isPlatformApi, signInRedirect, type Sessions } from "@/lib/session/console-routing";
import { formatDevToken, parseWorkspaceHeader, WORKSPACE_HEADER } from "@/lib/session/dev-token";
import { ACCOUNT_COOKIE, sealAccount, sealStaff, STAFF_COOKIE } from "@/lib/session/sso-session";
import { readStates, type CookieUpdate, type States } from "@/lib/session/proxy-sessions";
import { workspaceToken } from "@/lib/session/sso-tokens";

// ADR-012: the browser calls same-origin /api/*; this proxy rewrites it to
// the metastore with the Authorization of the request's session. Browser JS
// never holds a token. Sessions (architecture.yaml#web_app.auth.session,
// src/lib/session/proxy-sessions.ts): the identity-provider sessions in
// sealed host-only cookies - `Bearer <platform token>`, refreshed before it
// expires and re-scoped to the workspace a page calls as (X-Lake-Workspace,
// the workspace console's URL workspace) - and, with LAKE_WEB_DEV_SIGN_IN=1
// only, the static dev sessions (`dev:...`, `devplatform:...`). The platform
// session goes on /api/1.0/platform/* only, the account session everywhere
// else. Console pages without the session their console needs redirect to
// that console's sign-in.
//
// With LAKE_WEB_DOMAIN set, each console has its own host
// (architecture.yaml#web_app.hosts, src/lib/hosts/): the host decides the
// zone and the tenant, a session that does not match the host is not used
// (its pages go to that host's sign-in, its API calls carry no token), and
// paths of another console go to that console's host.
const METASTORE_URL = process.env.LAKE_METASTORE_URL ?? "http://127.0.0.1:8480";

const badWorkspace = () =>
  NextResponse.json({ error_code: "INVALID_PARAMETER_VALUE", message: "INVALID_PARAMETER_VALUE: bad workspace name" }, { status: 400 });

const otherWorkspace = () =>
  NextResponse.json(
    { error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: this console host serves another workspace." },
    { status: 403 },
  );

const refused = (f: AuthFailure) => NextResponse.json({ error_code: f.code || "PERMISSION_DENIED", message: f.message }, { status: f.status });

class OtherWorkspace extends Error {}

/** An API request's Authorization: a value, none, or the answer to send instead. */
type Authorization = string | null | NextResponse;

function forward(request: NextRequest, authorization: string | null): NextResponse {
  const { pathname, search } = request.nextUrl;
  const headers = new Headers(request.headers);
  headers.delete("authorization");
  headers.delete("cookie");
  headers.delete(WORKSPACE_HEADER);
  if (authorization) headers.set("authorization", authorization);
  const target = new URL(`${pathname}${search}`, METASTORE_URL);
  return NextResponse.rewrite(target, { request: { headers } });
}

/** The Authorization of an /api request for the sessions; `ownWorkspace` binds a workspace host to its workspace. */
async function authorization(pathname: string, states: States, asked: string | null): Promise<Authorization> {
  if (isPlatformApi(pathname)) {
    if (states.staff) return `Bearer ${states.staff.token}`;
    return states.devPlatform ? authorizationFor(pathname, { account: null, platform: states.devPlatform }, null) : null;
  }
  if (states.account) {
    const t = await workspaceToken(states.account, asked);
    return t.ok ? `Bearer ${t.token}` : refused(t);
  }
  return states.dev ? `Bearer ${formatDevToken(states.dev, asked)}` : null;
}

async function api(request: NextRequest, auth: () => Promise<Authorization>): Promise<NextResponse> {
  let value: Authorization;
  try {
    value = await auth();
  } catch (error) {
    return error instanceof OtherWorkspace ? otherWorkspace() : badWorkspace();
  }
  return value instanceof NextResponse ? value : forward(request, value);
}

/** The identity of the sessions (names only), as the routing rules see it. */
function identities(states: States): Sessions {
  const account = states.account ? { principal: states.account.principal, account: states.account.account } : states.dev;
  const platform = states.staff ? { principal: states.staff.principal } : states.devPlatform;
  return { account, platform };
}

/** The single-host behaviour (LAKE_WEB_DOMAIN unset): path roots on one host. */
async function singleHost(request: NextRequest, states: States): Promise<NextResponse> {
  const { pathname, search } = request.nextUrl;
  if (pathname === "/api" || pathname.startsWith("/api/")) {
    return api(request, () => authorization(pathname, states, parseWorkspaceHeader(request.headers.get(WORKSPACE_HEADER))));
  }
  if (pathname === "/sign-in" || pathname === ACCOUNT_PICKER_PATH) return NextResponse.next();
  const redirect = signInRedirect(pathname, search, identities(states));
  return redirect ? NextResponse.redirect(new URL(redirect, request.url)) : NextResponse.next();
}

type HostSession = { session: AccountSession | null; workspace: string | null };

/** The account session when it belongs to the host, with the host's workspace name on a workspace host. */
async function hostSession(host: ConsoleHost, states: States, bootstrapAccount: string): Promise<HostSession> {
  const none = { session: null, workspace: null };
  if (host.kind !== "account" && host.kind !== "workspace") return none;
  const sso = states.account;
  if (sso) {
    // Sealed and bound to this host when it was set (handoff); the account must still be the host's.
    const session = { principal: sso.principal, account: sso.account };
    if (host.kind === "account") return host.account === sso.account ? { session, workspace: null } : none;
    return sso.workspace ? { session, workspace: sso.workspace } : none;
  }
  if (!states.dev) return none;
  const session: AccountSession = { principal: states.dev.principal, account: states.dev.account ?? bootstrapAccount };
  if (host.kind === "account") return host.account === session.account ? { session, workspace: null } : none;
  const found = await findWorkspace(session, (w) => w.deployment_name === host.deployment);
  return found ? { session, workspace: found.name } : none;
}

async function hostApi(request: NextRequest, host: ConsoleHost, states: States, own: HostSession): Promise<Authorization> {
  const { pathname } = request.nextUrl;
  if (host.kind === "platform") return isPlatformApi(pathname) ? authorization(pathname, states, null) : null;
  if (!own.session || isPlatformApi(pathname)) return null;
  const asked = parseWorkspaceHeader(request.headers.get(WORKSPACE_HEADER));
  // A workspace host calls as its own workspace or at account level, never as another workspace.
  if (host.kind === "workspace" && asked !== null && asked !== own.workspace) throw new OtherWorkspace();
  return authorization(pathname, { ...states, staff: null, devPlatform: null }, asked);
}

/** A cross-host redirect asked by the client router (RSC fetch or prefetch): answer non-RSC so it loads the page instead. */
function isRouterFetch(request: NextRequest): boolean {
  return request.headers.has("rsc") || request.headers.has("next-router-prefetch");
}

function pageResponse(request: NextRequest, action: PageAction): NextResponse {
  if (action.type === "next") return NextResponse.next();
  if (action.type === "not-found") return new NextResponse("Not found", { status: 404, headers: { "content-type": "text/plain" } });
  if (action.crossHost && isRouterFetch(request)) return new NextResponse(null, { status: 200, headers: { "content-type": "text/html" } });
  return NextResponse.redirect(onRequestHost(action.location, request.nextUrl.protocol, request.headers.get("host")));
}

async function consoleHost(request: NextRequest, host: ConsoleHost, domain: string, states: States): Promise<NextResponse> {
  const own = await hostSession(host, states, process.env.LAKE_ACCOUNT_NAME ?? "dev");
  const { pathname, search } = request.nextUrl;
  if (pathname === "/api" || pathname.startsWith("/api/")) return api(request, () => hostApi(request, host, states, own));
  const action = routePage({
    host,
    pathname,
    search,
    session: own.session,
    platform: host.kind === "platform" ? identities(states).platform : null,
    workspace: own.workspace,
    platformOrigin: targetOrigin({ kind: "platform" }, domain, request.nextUrl.protocol, request.headers.get("host")),
  });
  return pageResponse(request, action);
}

/** Refreshed or ended sessions: their cookies change on whatever this request answers. */
function withCookies(request: NextRequest, response: NextResponse, updates: CookieUpdate[]): NextResponse {
  for (const u of updates) {
    if (u.kind === "account" && u.session) response.cookies.set(ACCOUNT_COOKIE, sealAccount(u.session), cookieOptions(request));
    else if (u.kind === "staff" && u.session) response.cookies.set(STAFF_COOKIE, sealStaff(u.session), cookieOptions(request));
    else response.cookies.delete(u.kind === "account" ? ACCOUNT_COOKIE : STAFF_COOKIE);
  }
  return response;
}

function cookieOptions(request: NextRequest) {
  return { httpOnly: true, sameSite: "lax" as const, secure: request.nextUrl.protocol === "https:", path: "/", maxAge: 60 * 60 * 12 };
}

export async function proxy(request: NextRequest): Promise<NextResponse> {
  const domain = webDomain();
  const requestHost = request.headers.get("host");
  const host = parseConsoleHost(requestHost, domain);
  const { states, updates } = await readStates(request.cookies, normalHost(requestHost));
  const response = host.kind === "single" || !domain ? await singleHost(request, states) : await consoleHost(request, host, domain, states);
  return withCookies(request, response, updates);
}

export const config = {
  // Everything except the sign-in route handlers, Next internals and static
  // files. The sign-in pages pass through (on a console host, /sign-in of
  // the platform host goes to /platform/sign-in).
  matcher: ["/((?!auth/|_next/|favicon.ico|.*\\.(?:svg|png|ico|txt)$).*)"],
};
