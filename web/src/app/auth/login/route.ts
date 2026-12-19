import { NextResponse, type NextRequest } from "next/server";
import { normalHost, onRequestHost, parseConsoleHost, splitHost } from "@/lib/hosts/console-host";
import { hostRequest, type HostRequest } from "@/lib/hosts/host-session";
import { nextWithinConsole } from "@/lib/session/console-routing";
import { authorizationUrl, OidcError, oidcClient } from "@/lib/session/oidc";
import { safeNextPath } from "@/lib/session/request-guards";
import { randomToken } from "@/lib/session/seal";
import { bindCookieName, CALLBACK_PATH, flowCookieName, FLOW_TTL_MS, LOGIN_PATH, openStart, sealFlow, sealStart, type Start } from "@/lib/session/sso-flow";

// GET /auth/login?console=platform|account&next=<path>: starts a sign-in
// through the identity provider (architecture.yaml#web_app.auth.sign_in),
// the "Continue with SSO" action of the sign-in pages. On a console host it
// hops to the bare domain with a sealed `start` naming this host; on the bare
// domain (or the one host without LAKE_WEB_DOMAIN) it keeps the PKCE
// verifier, nonce and state in a sealed cookie and sends the browser to the
// identity provider: the staff realm for the platform console, else the
// accounts realm - on an account host straight to that account's
// Organization.
function signInPath(start: Start): string {
  return start.console === "platform" ? "/platform/sign-in" : "/sign-in";
}

/** Back to the sign-in page of the host the sign-in started on. */
function failed(req: HostRequest, start: Start, error: string): NextResponse {
  return NextResponse.redirect(new URL(`${signInPath(start)}?error=${error}`, `${req.protocol}//${start.host}`));
}

function startHere(request: NextRequest, req: HostRequest): Start {
  const params = request.nextUrl.searchParams;
  const platform = req.host.kind === "platform" || (req.host.kind === "single" && params.get("console") === "platform");
  const kind = platform ? "platform" : "account";
  return { host: normalHost(req.requestHost), console: kind, next: nextWithinConsole(kind, safeNextPath(params.get("next"))) };
}

/** The account whose Organization an account host's sign-in goes to. */
function organizationOf(start: Start, domain: string | null): string | undefined {
  if (start.console !== "account" || !domain) return undefined;
  const host = parseConsoleHost(start.host, domain);
  return host.kind === "account" ? host.account : undefined;
}

export async function GET(request: NextRequest) {
  const req = hostRequest(request);
  if (req.host.kind === "unknown") return new NextResponse("Not found", { status: 404, headers: { "content-type": "text/plain" } });
  if (req.domain && req.host.kind !== "single" && req.host.kind !== "bare") {
    // The callback lives on the bare domain only: hop there first.
    const url = new URL(LOGIN_PATH, `${req.protocol}//${req.domain}${splitHost(req.requestHost).port}`);
    // The handoff back here must come with this host-only nonce (Start.bind).
    const bind = randomToken();
    url.searchParams.set("start", sealStart({ ...startHere(request, req), bind }));
    const hop = NextResponse.redirect(url);
    hop.cookies.set(bindCookieName(bind), bind, {
      httpOnly: true,
      sameSite: "lax",
      secure: req.protocol === "https:",
      path: "/auth",
      maxAge: FLOW_TTL_MS / 1000,
    });
    return hop;
  }
  const relayed = request.nextUrl.searchParams.get("start");
  const start = relayed !== null ? openStart(relayed) : startHere(request, req);
  if (!start) return NextResponse.redirect(onRequestHost("/sign-in?error=state", req.protocol, req.requestHost));
  const client = oidcClient(start.console === "platform" ? "staff" : "accounts");
  if (!client) return failed(req, start, "not-configured");

  const flow = { state: randomToken(), verifier: randomToken(48), nonce: randomToken(), start, exp: Date.now() + FLOW_TTL_MS };
  let location: string;
  try {
    location = await authorizationUrl(client, {
      redirectUri: onRequestHost(CALLBACK_PATH, req.protocol, req.requestHost).toString(),
      state: flow.state,
      nonce: flow.nonce,
      verifier: flow.verifier,
      organization: organizationOf(start, req.domain),
    });
  } catch (error) {
    return failed(req, start, error instanceof OidcError && error.kind === "refused" ? "sso" : "unavailable");
  }
  const response = NextResponse.redirect(location);
  response.cookies.set(flowCookieName(flow.state), sealFlow(flow), {
    httpOnly: true,
    sameSite: "lax",
    secure: req.protocol === "https:",
    path: "/auth",
    maxAge: FLOW_TTL_MS / 1000,
  });
  return response;
}
