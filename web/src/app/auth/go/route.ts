import { NextResponse, type NextRequest } from "next/server";
import { onRequestHost } from "@/lib/hosts/console-host";
import { findWorkspace, type AccountSession } from "@/lib/hosts/directory";
import { bootstrapAccount, handoffUrl, hostRequest, type Landing } from "@/lib/hosts/host-session";
import { workspaceOfPath } from "@/lib/hosts/host-routing";
import { parseSession, SESSION_COOKIE } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";

// GET /auth/go?workspace=<name>&next=<path> or ?to=account&next=<path>: a
// link from one console host to another host of the same account
// (architecture.yaml#web_app.hosts). src/proxy.ts sends cross-host paths
// here. The session must belong to this host; it leaves only as a one-time
// code signed for the target host (/auth/handoff there), minted for a page
// navigation only. Without LAKE_WEB_DOMAIN it is a plain redirect to `next`.
const notFound = (message: string) => new NextResponse(message, { status: 404, headers: { "content-type": "text/plain" } });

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
  const raw = parseSession(request.cookies.get(SESSION_COOKIE)?.value);
  if (!raw) return signIn;
  const session: AccountSession = { principal: raw.principal, account: raw.account ?? bootstrapAccount() };
  const host = req.host;
  if (host.kind === "account" && host.account !== session.account) return signIn;
  if (host.kind === "workspace" && !(await findWorkspace(session, (w) => w.deployment_name === host.deployment))) return signIn;

  let landing: Landing;
  if (params.get("to") === "account") {
    landing = { target: { kind: "account", account: session.account }, next: next === "/" ? "/account" : next };
  } else {
    const name = params.get("workspace") ?? "";
    const found = name ? await findWorkspace(session, (w) => w.name === name) : null;
    if (!found) return notFound(`Workspace ${name} is not one of ${session.principal}'s in account ${session.account}.`);
    const path = workspaceOfPath(next) === name ? next : `/w/${encodeURIComponent(name)}`;
    landing = { target: { kind: "workspace", deployment: found.deployment_name }, next: path };
  }
  return NextResponse.redirect(handoffUrl(req, session, landing), 303);
}
