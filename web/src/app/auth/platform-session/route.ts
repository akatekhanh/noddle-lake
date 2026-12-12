import { NextResponse, type NextRequest } from "next/server";
import { hostRequest } from "@/lib/hosts/host-session";
import { isValidName, PLATFORM_COOKIE } from "@/lib/session/dev-token";
import { invalid, NAME_RULE, refuseForeign, setSessionCookie } from "@/lib/session/session-route";

// Development sign-in of the platform console (ADR-024, ADR-016 default):
// its own cookie and session kind. The proxy sends it as
// `Bearer devplatform:<name>` on /api/1.0/platform/* only, and the account
// and workspace consoles never read it. With one host per console
// (architecture.yaml#web_app.hosts) only the platform host sets it.
export async function POST(request: NextRequest) {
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
  const response = NextResponse.json({ signedOut: true });
  response.cookies.delete(PLATFORM_COOKIE);
  return response;
}
