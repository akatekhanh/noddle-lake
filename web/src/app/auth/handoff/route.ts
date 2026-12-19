import { NextResponse, type NextRequest } from "next/server";
import { normalHost, onRequestHost } from "@/lib/hosts/console-host";
import { consumeHandoff, type HandoffSession } from "@/lib/hosts/handoff";
import { hostRequest, type HostRequest } from "@/lib/hosts/host-session";
import { encodeSession, SESSION_COOKIE } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { bindCookieName } from "@/lib/session/sso-flow";
import { setSessionCookie } from "@/lib/session/session-route";
import { ACCOUNT_COOKIE, devSignInEnabled, sealAccount, sealStaff, STAFF_COOKIE } from "@/lib/session/sso-session";

// GET /auth/handoff?code=<one-time code>: the target end of a move between
// console hosts and of a sign-in that started on another host
// (architecture.yaml#web_app.hosts). The code must be sealed by this web
// server, unexpired (60 s), bound to this host and unused; then its session
// becomes a host-only cookie here: an account or dev session on an account
// or workspace host, a staff session on the platform host. A code from
// another site's page is refused (login CSRF).

/** The cookie a session becomes on this host, or null when this host does not hold that kind. */
function cookieOf(req: HostRequest, s: HandoffSession): { name: string; value: string } | null {
  const kind = req.host.kind;
  if (s.kind === "staff") return kind === "platform" ? { name: STAFF_COOKIE, value: sealStaff(s.session) } : null;
  if (kind === "account" && req.host.account !== (s.kind === "account" ? s.session.account : s.account)) return null;
  if (kind !== "account" && kind !== "workspace") return null;
  if (s.kind === "account") return { name: ACCOUNT_COOKIE, value: sealAccount(s.session) };
  return devSignInEnabled() ? { name: SESSION_COOKIE, value: encodeSession({ principal: s.principal, account: s.account }) } : null;
}

/**
 * Login CSRF guard: a code from a sign-in that started on this host must come
 * with that host's bind cookie, whatever sites the redirects crossed (the
 * identity provider is one). Other codes - moves between hosts, dev sessions -
 * must not come from a cross-site page; under the dev domain `localhost`
 * every console host is its own site (public suffix rules), so that check
 * does not apply there.
 */
function fromThisBrowser(request: NextRequest, req: HostRequest, bind: string | undefined): boolean {
  if (bind) return request.cookies.get(bindCookieName(bind))?.value === bind;
  return request.headers.get("sec-fetch-site") !== "cross-site" || req.domain === "localhost";
}

export async function GET(request: NextRequest) {
  const req = hostRequest(request);
  const kind = req.host.kind;
  if (kind !== "account" && kind !== "workspace" && kind !== "platform") {
    return new NextResponse("Not found", { status: 404, headers: { "content-type": "text/plain" } });
  }
  const here = (path: string) => onRequestHost(path, req.protocol, req.requestHost);
  const expired = NextResponse.redirect(here(`${kind === "platform" ? "/platform/sign-in" : "/sign-in"}?expired=1`));
  const result = consumeHandoff(request.nextUrl.searchParams.get("code") ?? "", normalHost(req.requestHost));
  if (!result.ok || !fromThisBrowser(request, req, result.claims.bind)) return expired;
  const cookie = cookieOf(req, result.claims.session);
  if (!cookie) return expired;
  const response = NextResponse.redirect(here(safeNextPath(result.claims.next)));
  if (result.claims.bind) response.cookies.set(bindCookieName(result.claims.bind), "", { path: "/auth", maxAge: 0 });
  return setSessionCookie(response, request, cookie.name, cookie.value);
}

