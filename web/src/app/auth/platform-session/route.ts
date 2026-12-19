import { NextResponse, type NextRequest } from "next/server";
import { normalHost } from "@/lib/hosts/console-host";
import { hostRequest } from "@/lib/hosts/host-session";
import { isValidName, PLATFORM_COOKIE } from "@/lib/session/dev-token";
import { endIdpSession, oidcClient } from "@/lib/session/oidc";
import { devFormDisabled, invalid, NAME_RULE, refuseForeign, setSessionCookie } from "@/lib/session/session-route";
import { openStaff, STAFF_COOKIE } from "@/lib/session/sso-session";

// The platform console's session (ADR-024): its own cookies and session
// kind, never read by the account and workspace consoles. DELETE signs out:
// it clears the staff session (and a dev one) and ends the session at the
// staff realm. POST is the static dev-token form (LAKE_WEB_DEV_SIGN_IN=1
// only; 404 otherwise): the proxy sends it as `Bearer devplatform:<name>` on
// /api/1.0/platform/* only. With one host per console
// (architecture.yaml#web_app.hosts) only the platform host sets either.
export async function POST(request: NextRequest) {
  const off = devFormDisabled();
  if (off) return off;
  const refused = refuseForeign(request, true);
  if (refused) return refused;
  const { host } = hostRequest(request);
  if (host.kind !== "single" && host.kind !== "platform") {
    return NextResponse.json({ error_code: "PERMISSION_DENIED", message: "Platform sessions exist only on the platform host." }, { status: 403 });
  }
  const body = (await request.json().catch(() => ({}))) as { principal?: unknown };
  const principal = typeof body.principal === "string" ? body.principal.trim() : "";
  if (!isValidName(principal)) return invalid(NAME_RULE);
  return setSessionCookie(NextResponse.json({ principal }), request, PLATFORM_COOKIE, principal);
}

export async function DELETE(request: NextRequest) {
  const refused = refuseForeign(request, false);
  if (refused) return refused;
  const sso = openStaff(request.cookies.get(STAFF_COOKIE)?.value, normalHost(request.headers.get("host") ?? request.nextUrl.host));
  const client = oidcClient("staff");
  if (sso && client) await endIdpSession(client, sso.refresh);
  const response = NextResponse.json({ signedOut: true });
  response.cookies.delete(STAFF_COOKIE);
  response.cookies.delete(PLATFORM_COOKIE);
  return response;
}
