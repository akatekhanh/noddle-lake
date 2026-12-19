import { NextResponse, type NextRequest } from "next/server";
import { onRequestHost } from "@/lib/hosts/console-host";
import { hostRequest, type HostRequest } from "@/lib/hosts/host-session";
import { OidcError, oidcClient, redeemCode, type IdpTokens } from "@/lib/session/oidc";
import { completeAccount, completeStaff, type Outcome } from "@/lib/session/sso-complete";
import { CALLBACK_PATH, flowCookieName, openFlow, type SignInError, type Start } from "@/lib/session/sso-flow";
import { jwtClaims } from "@/lib/session/sso-session";
import { setSessionCookie } from "@/lib/session/session-route";

// GET /auth/callback?code=...&state=...: the one redirect URI of both
// identity-provider clients, on the bare domain (architecture.yaml
// #web_app.auth.sign_in). The state must match the sealed flow cookie this
// browser got at /auth/login; the code is redeemed with its PKCE verifier,
// the ID token's nonce checked, and the ID token exchanged at the metastore
// for a platform token. The session then lands on the host the sign-in
// started from (a one-time handoff code) or, on the bare domain with
// several accounts, the account picker comes first.
function back(req: HostRequest, start: Start | null, error: SignInError): NextResponse {
  const path = start?.console === "platform" ? "/platform/sign-in" : "/sign-in";
  const origin = start ? `${req.protocol}//${start.host}` : `${req.protocol}//${req.requestHost}`;
  return NextResponse.redirect(new URL(`${path}?error=${error}`, origin));
}

function withoutFlow(response: NextResponse, state: string | null): NextResponse {
  if (state) response.cookies.set(flowCookieName(state), "", { path: "/auth", maxAge: 0 });
  return response;
}

async function redeem(req: HostRequest, start: Start, code: string, verifier: string, nonce: string): Promise<IdpTokens | SignInError> {
  const client = oidcClient(start.console === "platform" ? "staff" : "accounts");
  if (!client) return "not-configured";
  try {
    const tokens = await redeemCode(client, code, verifier, onRequestHost(CALLBACK_PATH, req.protocol, req.requestHost).toString());
    return jwtClaims(tokens.idToken)?.nonce === nonce ? tokens : "state";
  } catch (error) {
    return error instanceof OidcError && error.kind === "unavailable" ? "unavailable" : "sso";
  }
}

export async function GET(request: NextRequest) {
  const req = hostRequest(request);
  if (req.host.kind !== "single" && req.host.kind !== "bare") {
    return new NextResponse("Not found", { status: 404, headers: { "content-type": "text/plain" } });
  }
  const params = request.nextUrl.searchParams;
  const state = params.get("state");
  const flow = state ? openFlow(request.cookies.get(flowCookieName(state))?.value, state) : null;
  if (!flow) return withoutFlow(back(req, null, "state"), state);
  const idpError = params.get("error");
  if (idpError) return withoutFlow(back(req, flow.start, idpError === "access_denied" ? "cancelled" : "sso"), state);
  const code = params.get("code");
  if (!code) return withoutFlow(back(req, flow.start, "sso"), state);

  const tokens = await redeem(req, flow.start, code, flow.verifier, flow.nonce);
  if (typeof tokens === "string") return withoutFlow(back(req, flow.start, tokens), state);
  const outcome: Outcome = flow.start.console === "platform" ? await completeStaff(req, flow.start, tokens) : await completeAccount(req, flow.start, tokens);
  if (!outcome.ok) return withoutFlow(back(req, flow.start, outcome.error), state);
  const response = withoutFlow(NextResponse.redirect(onRequestHost(outcome.location, req.protocol, req.requestHost), 303), state);
  return outcome.cookie ? setSessionCookie(response, request, outcome.cookie.name, outcome.cookie.value) : response;
}
