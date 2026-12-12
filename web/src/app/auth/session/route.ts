import { NextResponse, type NextRequest } from "next/server";
import { bootstrapAccount, handoffUrl, hostRequest, isSameHost, signInLanding } from "@/lib/hosts/host-session";
import { encodeSession, isValidAccountName, isValidName, SESSION_COOKIE } from "@/lib/session/dev-token";
import { ACCOUNT_RULE, invalid, NAME_RULE, refuseForeign, setSessionCookie } from "@/lib/session/session-route";

// Development sign-in of the account and workspace consoles (ADR-016
// default). Sets or clears the HttpOnly cookie holding the principal and,
// from phase 5, the account; no business logic here - the metastore
// validates the token built from it on every call. The platform session
// has its own route and cookie (../platform-session/route.ts).
//
// With one host per console (architecture.yaml#web_app.hosts) the cookie is
// set only on the host the session lands on: this host when it is that
// host, else the answer's `redirect` is a one-time handoff URL to it
// (src/lib/hosts/host-session.ts). The platform host never holds this
// session.
type Body = { principal?: unknown; account?: unknown; workspace?: unknown; console?: unknown; next?: unknown };

const text = (v: unknown) => (typeof v === "string" && v.trim() !== "" ? v.trim() : null);

export async function POST(request: NextRequest) {
  const refused = refuseForeign(request, true);
  if (refused) return refused;
  const body = (await request.json().catch(() => ({}))) as Body;
  const principal = text(body.principal) ?? "";
  const account = text(body.account);
  if (!isValidName(principal)) return invalid(NAME_RULE);
  if (account !== null && !isValidAccountName(account)) return invalid(ACCOUNT_RULE);

  const req = hostRequest(request);
  if (req.host.kind === "single") {
    const session = { principal, account };
    return setSessionCookie(NextResponse.json(session), request, SESSION_COOKIE, encodeSession(session));
  }
  if (req.host.kind === "platform" || req.host.kind === "unknown") {
    return NextResponse.json({ error_code: "PERMISSION_DENIED", message: "This host does not hold account sessions." }, { status: 403 });
  }
  const session = { principal, account: account ?? bootstrapAccount() };
  if (req.host.kind === "account" && session.account !== req.host.account) {
    return invalid(`This console signs in to account ${req.host.account} only.`);
  }
  const workspace = text(body.workspace);
  const result = await signInLanding(req.host, session, {
    workspace: workspace ?? undefined,
    console: body.console === "account" ? "account" : undefined,
    next: text(body.next) ?? "/",
  });
  if (!result.ok) return NextResponse.json({ error_code: result.status === 403 ? "PERMISSION_DENIED" : "INVALID_PARAMETER_VALUE", message: result.message }, { status: result.status });
  if (isSameHost(req, result.landing.target)) {
    const response = NextResponse.json({ ...session, redirect: result.landing.next });
    return setSessionCookie(response, request, SESSION_COOKIE, encodeSession(session));
  }
  return NextResponse.json({ ...session, redirect: handoffUrl(req, session, result.landing) });
}

export async function DELETE(request: NextRequest) {
  const refused = refuseForeign(request, false);
  if (refused) return refused;
  const response = NextResponse.json({ signedOut: true });
  response.cookies.delete(SESSION_COOKIE);
  return response;
}
