import { NextResponse, type NextRequest } from "next/server";
import { onRequestHost, parseConsoleHost, targetOrigin, webDomain, type ConsoleHost } from "@/lib/hosts/console-host";
import { findWorkspace, type AccountSession } from "@/lib/hosts/directory";
import { routePage, type PageAction } from "@/lib/hosts/host-routing";
import { authorizationFor, isPlatformApi, signInRedirect, type Sessions } from "@/lib/session/console-routing";
import {
  formatDevToken,
  parsePlatformSession,
  parseSession,
  parseWorkspaceHeader,
  PLATFORM_COOKIE,
  SESSION_COOKIE,
  WORKSPACE_HEADER,
} from "@/lib/session/dev-token";

// ADR-012: the browser calls same-origin /api/*; this proxy rewrites it to
// the metastore and attaches the dev token built from the HttpOnly session
// cookies (src/lib/session/console-routing.ts): the platform session's
// `devplatform:<name>` on /api/1.0/platform/*, the account session's
// `dev:<name>@<account>/<workspace>` everywhere else, with the workspace
// from the X-Lake-Workspace header (the workspace console's URL workspace).
// Browser JS never holds a token. Console pages without the session their
// console needs redirect to that console's sign-in.
//
// With LAKE_WEB_DOMAIN set, each console has its own host
// (architecture.yaml#web_app.hosts, src/lib/hosts/): the host decides the
// zone and the tenant, a session that does not match the host is not used
// (its pages go to that host's sign-in, its API calls carry no token), and
// paths of another console go to that console's host.
const METASTORE_URL = process.env.LAKE_METASTORE_URL ?? "http://127.0.0.1:8480";

function sessionsOf(request: NextRequest): Sessions {
  return {
    account: parseSession(request.cookies.get(SESSION_COOKIE)?.value),
    platform: parsePlatformSession(request.cookies.get(PLATFORM_COOKIE)?.value),
  };
}

const badWorkspace = () =>
  NextResponse.json({ error_code: "INVALID_PARAMETER_VALUE", message: "INVALID_PARAMETER_VALUE: bad workspace name" }, { status: 400 });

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

/** The single-host behaviour (LAKE_WEB_DOMAIN unset): path roots on one host. */
function singleHost(request: NextRequest, sessions: Sessions): NextResponse {
  const { pathname, search } = request.nextUrl;
  if (pathname === "/api" || pathname.startsWith("/api/")) {
    try {
      return forward(request, authorizationFor(pathname, sessions, request.headers.get(WORKSPACE_HEADER)));
    } catch {
      return badWorkspace();
    }
  }
  if (pathname === "/sign-in") return NextResponse.next();
  const redirect = signInRedirect(pathname, search, sessions);
  return redirect ? NextResponse.redirect(new URL(redirect, request.url)) : NextResponse.next();
}

/** The account session when it belongs to the host, with the host's workspace name on a workspace host. */
async function hostSession(host: ConsoleHost, sessions: Sessions, bootstrapAccount: string) {
  const raw = sessions.account;
  if (!raw || (host.kind !== "account" && host.kind !== "workspace")) return { session: null, workspace: null };
  const session: AccountSession = { principal: raw.principal, account: raw.account ?? bootstrapAccount };
  if (host.kind === "account") return host.account === session.account ? { session, workspace: null } : { session: null, workspace: null };
  const found = await findWorkspace(session, (w) => w.deployment_name === host.deployment);
  return found ? { session, workspace: found.name } : { session: null, workspace: null };
}

class OtherWorkspace extends Error {}

const otherWorkspace = () =>
  NextResponse.json(
    { error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: this console host serves another workspace." },
    { status: 403 },
  );

function hostApiAuthorization(request: NextRequest, host: ConsoleHost, sessions: Sessions, session: AccountSession | null, workspace: string | null) {
  const { pathname } = request.nextUrl;
  if (host.kind === "platform") return isPlatformApi(pathname) && sessions.platform ? `Bearer devplatform:${sessions.platform.principal}` : null;
  if (!session || isPlatformApi(pathname)) return null;
  const asked = parseWorkspaceHeader(request.headers.get(WORKSPACE_HEADER));
  // A workspace host calls as its own workspace or at account level, never as another workspace.
  if (host.kind === "workspace" && asked !== null && asked !== workspace) throw new OtherWorkspace();
  return `Bearer ${formatDevToken(session, asked)}`;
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

export async function proxy(request: NextRequest): Promise<NextResponse> {
  const sessions = sessionsOf(request);
  const domain = webDomain();
  const host = parseConsoleHost(request.headers.get("host"), domain);
  if (host.kind === "single" || !domain) return singleHost(request, sessions);

  const bootstrapAccount = process.env.LAKE_ACCOUNT_NAME ?? "dev";
  const { session, workspace } = await hostSession(host, sessions, bootstrapAccount);
  const { pathname, search } = request.nextUrl;
  if (pathname === "/api" || pathname.startsWith("/api/")) {
    try {
      return forward(request, hostApiAuthorization(request, host, sessions, session, workspace));
    } catch (error) {
      return error instanceof OtherWorkspace ? otherWorkspace() : badWorkspace();
    }
  }
  const action = routePage({
    host,
    pathname,
    search,
    session,
    platform: host.kind === "platform" ? sessions.platform : null,
    workspace,
    platformOrigin: targetOrigin({ kind: "platform" }, domain, request.nextUrl.protocol, request.headers.get("host")),
  });
  return pageResponse(request, action);
}

export const config = {
  // Everything except the sign-in route handlers, Next internals and static
  // files. The sign-in pages pass through (on a console host, /sign-in of
  // the platform host goes to /platform/sign-in).
  matcher: ["/((?!auth/|_next/|favicon.ico|.*\\.(?:svg|png|ico|txt)$).*)"],
};
