import { NextResponse, type NextRequest } from "next/server";
import { ACCOUNT_AUDIENCE, exchangeToken } from "@/lib/api/auth";
import { normalHost, onRequestHost } from "@/lib/hosts/console-host";
import { findWorkspace, type AccountSession } from "@/lib/hosts/directory";
import type { HandoffSession } from "@/lib/hosts/handoff";
import { bootstrapAccount, devHandoff, handoffUrl, hostRequest, landingHost, type HostRequest, type Landing } from "@/lib/hosts/host-session";
import { workspaceOfPath } from "@/lib/hosts/host-routing";
import { parseSession, SESSION_COOKIE } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { ACCOUNT_COOKIE, devSignInEnabled, openAccount, type AccountSso } from "@/lib/session/sso-session";
import { workspaceToken } from "@/lib/session/sso-tokens";

// GET /auth/go?workspace=<name>&next=<path> or ?to=account&next=<path>: a
// link from one console host to another host of the same account
// (architecture.yaml#web_app.hosts). src/proxy.ts sends cross-host paths
// here. The session must belong to this host; it leaves only as a one-time
// code sealed for the target host (/auth/handoff there), minted for a page
// navigation only. An identity-provider session is re-exchanged for the
// target workspace first (web_app.auth.session). Without LAKE_WEB_DOMAIN it
// is a plain redirect to `next`.
const notFound = (message: string) => new NextResponse(message, { status: 404, headers: { "content-type": "text/plain" } });

type Current = { session: AccountSession; sso: AccountSso | null };

/** This host's account session: an identity-provider one, else a dev one (LAKE_WEB_DEV_SIGN_IN). */
function current(request: NextRequest, req: HostRequest): Current | null {
  const sso = openAccount(request.cookies.get(ACCOUNT_COOKIE)?.value, normalHost(req.requestHost));
  if (sso) return { session: { principal: sso.principal, account: sso.account, bearer: `Bearer ${sso.token}` }, sso };
  if (!devSignInEnabled()) return null;
  const raw = parseSession(request.cookies.get(SESSION_COOKIE)?.value);
  return raw ? { session: { principal: raw.principal, account: raw.account ?? bootstrapAccount() }, sso: null } : null;
}

/** The session to carry to the landing: a dev session as is, an identity-provider one re-scoped to its workspace. */
async function carried(req: HostRequest, cur: Current, landing: Landing): Promise<HandoffSession | null> {
  if (!cur.sso) return devHandoff(cur.session);
  const workspace = landing.workspace ?? null;
  const t = workspace === cur.sso.workspace ? { ok: true as const, token: cur.sso.token, exp: cur.sso.exp } : await exchangeToken({ subject: cur.sso.token, type: "access_token", workspace, audience: ACCOUNT_AUDIENCE });
  if (!t.ok) return null;
  return { kind: "account", session: { ...cur.sso, host: landingHost(req, landing.target), workspace, token: t.token, exp: t.exp } };
}

export async function GET(request: NextRequest) {
  const params = request.nextUrl.searchParams;
  const next = safeNextPath(params.get("next"));
  const req = hostRequest(request);
  const here = (path: string) => onRequestHost(path, req.protocol, req.requestHost);
  if (req.host.kind === "single") return NextResponse.redirect(here(next));
  if (req.host.kind !== "account" && req.host.kind !== "workspace") return notFound("Not found");
  const mode = request.headers.get("sec-fetch-mode");
  if (mode && mode !== "navigate") return new NextResponse("Open this link as a page.", { status: 400 });

  const signIn = NextResponse.redirect(here(`/sign-in?next=${encodeURIComponent(next)}`));
  const cur = current(request, req);
  if (!cur) return signIn;
  const host = req.host;
  if (host.kind === "account" && host.account !== cur.session.account) return signIn;
  // The directory is read at account level: an identity-provider session re-scopes its token first.
  if (cur.sso) {
    const level = await workspaceToken(cur.sso, null);
    if (!level.ok) return signIn;
    cur.session.bearer = `Bearer ${level.token}`;
  }
  if (host.kind === "workspace" && !cur.sso && !(await findWorkspace(cur.session, (w) => w.deployment_name === host.deployment))) return signIn;

  let landing: Landing;
  if (params.get("to") === "account") {
    landing = { target: { kind: "account", account: cur.session.account }, next: next === "/" ? "/account" : next };
  } else {
    const name = params.get("workspace") ?? "";
    const found = name ? await findWorkspace(cur.session, (w) => w.name === name) : null;
    if (!found) return notFound(`Workspace ${name} is not one of ${cur.session.principal}'s in account ${cur.session.account}.`);
    const path = workspaceOfPath(next) === name ? next : `/w/${encodeURIComponent(name)}`;
    landing = { target: { kind: "workspace", deployment: found.deployment_name }, next: path, workspace: found.name };
  }
  const session = await carried(req, cur, landing);
  if (!session) return notFound(`Workspace ${landing.workspace ?? ""} is not open to ${cur.session.principal}.`);
  return NextResponse.redirect(handoffUrl(req, session, landing), 303);
}
