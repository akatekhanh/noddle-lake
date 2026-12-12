import { NextResponse, type NextRequest } from "next/server";
import { normalHost, onRequestHost } from "@/lib/hosts/console-host";
import { consumeHandoff } from "@/lib/hosts/handoff";
import { hostRequest } from "@/lib/hosts/host-session";
import { encodeSession, SESSION_COOKIE } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { setSessionCookie } from "@/lib/session/session-route";

// GET /auth/handoff?code=<one-time code>: the target end of a move between
// console hosts of one account (architecture.yaml#web_app.hosts). The code
// must be signed by this web server, unexpired (60 s), bound to this host
// and unused; then the account session becomes a host-only cookie here.
// A code from another site's page is refused (login CSRF).
export async function GET(request: NextRequest) {
  const req = hostRequest(request);
  if (req.host.kind !== "account" && req.host.kind !== "workspace") {
    return new NextResponse("Not found", { status: 404, headers: { "content-type": "text/plain" } });
  }
  const here = (path: string) => onRequestHost(path, req.protocol, req.requestHost);
  const expired = NextResponse.redirect(here("/sign-in?expired=1"));
  if (request.headers.get("sec-fetch-site") === "cross-site") return expired;
  const result = consumeHandoff(request.nextUrl.searchParams.get("code") ?? "", normalHost(req.requestHost));
  if (!result.ok) return expired;
  const { principal, account, next } = result.claims;
  if (req.host.kind === "account" && req.host.account !== account) return expired;
  const response = NextResponse.redirect(here(safeNextPath(next)));
  return setSessionCookie(response, request, SESSION_COOKIE, encodeSession({ principal, account }));
}
