import { NextResponse, type NextRequest } from "next/server";
import { normalHost } from "@/lib/hosts/console-host";
import { bootstrapAccount, devHandoff, handoffUrl, hostRequest, isSameHost, signInLanding } from "@/lib/hosts/host-session";
import { encodeSession, isValidAccountName, isValidName, SESSION_COOKIE } from "@/lib/session/dev-token";
import { endIdpSession, oidcClient } from "@/lib/session/oidc";
import { ACCOUNT_RULE, devFormDisabled, invalid, NAME_RULE, refuseForeign, setSessionCookie } from "@/lib/session/session-route";
import { ACCOUNT_COOKIE, openAccount } from "@/lib/session/sso-session";

// The account session of the account and workspace consoles.
// DELETE signs out: it clears this host's cookies (the identity-provider
// session and a dev session) and ends the session at the identity provider
// (architecture.yaml#web_app.auth.session).
// POST is the static dev-token form (LAKE_WEB_DEV_SIGN_IN=1 only; 404
// otherwise): it sets the HttpOnly cookie holding the principal and the
// account; the metastore validates the dev token built from it on every
// call and accepts it only with LAKE_DEV_AUTH on loopback.
//
// With one host per console (architecture.yaml#web_app.hosts) the cookie is
// set only on the host the session lands on: this host when it is that
// host, else the answer's `redirect` is a one-time handoff URL to it
// (src/lib/hosts/host-session.ts). The platform host never holds this
// session.
type Body = { principal?: unknown; account?: unknown; workspace?: unknown; console?: unknown; next?: unknown };

const text = (v: unknown) => (typeof v === "string" && v.trim() !== "" ? v.trim() : null);

export async function POST(request: NextRequest) {
  const off = devFormDisabled();
  if (off) return off;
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
  return NextResponse.json({ ...session, redirect: handoffUrl(req, devHandoff(session), result.landing) });
}

export async function DELETE(request: NextRequest) {
  const refused = refuseForeign(request, false);
  if (refused) return refused;
  const sso = openAccount(request.cookies.get(ACCOUNT_COOKIE)?.value, normalHost(request.headers.get("host") ?? request.nextUrl.host));
  const client = oidcClient("accounts");
  if (sso && client) await endIdpSession(client, sso.refresh);
  const response = NextResponse.json({ signedOut: true });
  response.cookies.delete(ACCOUNT_COOKIE);
  response.cookies.delete(SESSION_COOKIE);
  return response;
}
