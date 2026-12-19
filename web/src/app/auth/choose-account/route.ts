import { NextResponse, type NextRequest } from "next/server";
import { hostRequest } from "@/lib/hosts/host-session";
import { OidcError, oidcClient, refreshTokens, type IdpTokens } from "@/lib/session/oidc";
import { completeChoice } from "@/lib/session/sso-complete";
import { openPending, PENDING_COOKIE, SIGN_IN_ERRORS } from "@/lib/session/sso-flow";
import { jwtClaims } from "@/lib/session/sso-session";
import { refuseForeign, setSessionCookie } from "@/lib/session/session-route";

// POST /auth/choose-account {account}: the account picker's choice after a
// sign-in on the bare domain by a user of several accounts
// (architecture.yaml#web_app.auth.sign_in). The pending sign-in (sealed
// cookie, 10 minutes) lands on that account's console host; the answer's
// `redirect` is where the browser goes next.
const ID_TOKEN_MARGIN_S = 30;

async function freshTokens(idToken: string, refresh: string): Promise<IdpTokens | null> {
  const exp = jwtClaims(idToken)?.exp;
  if (typeof exp === "number" && exp - Date.now() / 1000 > ID_TOKEN_MARGIN_S) return { idToken, refreshToken: refresh };
  const client = oidcClient("accounts");
  if (!client) return null;
  try {
    return await refreshTokens(client, refresh);
  } catch (error) {
    if (error instanceof OidcError && error.kind === "unavailable") throw error;
    return null;
  }
}

const refused = (status: number, message: string) => NextResponse.json({ error_code: status === 401 ? "UNAUTHENTICATED" : "PERMISSION_DENIED", message }, { status });

export async function POST(request: NextRequest) {
  const foreign = refuseForeign(request, true);
  if (foreign) return foreign;
  const req = hostRequest(request);
  const pending = openPending(request.cookies.get(PENDING_COOKIE)?.value);
  if (!pending) return refused(401, SIGN_IN_ERRORS.state);
  const body = (await request.json().catch(() => ({}))) as { account?: unknown };
  const account = typeof body.account === "string" ? body.account : "";
  if (!pending.accounts.some((a) => a.name === account)) return refused(403, SIGN_IN_ERRORS["no-account"]);
  let tokens: IdpTokens | null;
  try {
    tokens = await freshTokens(pending.idToken, pending.refresh);
  } catch {
    return NextResponse.json({ error_code: "TEMPORARILY_UNAVAILABLE", message: SIGN_IN_ERRORS.unavailable }, { status: 503 });
  }
  if (!tokens) return refused(401, SIGN_IN_ERRORS.state);
  const outcome = await completeChoice(req, pending.start, tokens, account);
  if (!outcome.ok) return refused(outcome.error === "unavailable" ? 503 : 403, SIGN_IN_ERRORS[outcome.error]);
  const response = NextResponse.json({ redirect: outcome.location });
  response.cookies.set(PENDING_COOKIE, "", { path: "/", maxAge: 0 });
  return outcome.cookie ? setSessionCookie(response, request, outcome.cookie.name, outcome.cookie.value) : response;
}
