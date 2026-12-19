import { NextRequest } from "next/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mintHandoff, type HandoffSession } from "@/lib/hosts/handoff";
import { bindCookieName } from "@/lib/session/sso-flow";
import { ACCOUNT_COOKIE } from "@/lib/session/sso-session";
import { GET } from "./route";

const HOST = "acme.admin.localhost:3470";
const session: HandoffSession = {
  kind: "account",
  session: { host: HOST, principal: "alice", account: "acme", workspace: null, token: "t", exp: Date.now() + 600_000, refresh: "r" },
};

function request(code: string, opts: { cookie?: string; site?: string } = {}): NextRequest {
  const headers: Record<string, string> = { host: HOST };
  if (opts.cookie) headers.cookie = opts.cookie;
  if (opts.site) headers["sec-fetch-site"] = opts.site;
  return new NextRequest(`http://${HOST}/auth/handoff?code=${encodeURIComponent(code)}`, { headers });
}

const sessionSet = (res: Response) => (res.headers.get("set-cookie") ?? "").includes(`${ACCOUNT_COOKIE}=`);

describe("GET /auth/handoff", () => {
  beforeEach(() => vi.stubEnv("LAKE_WEB_DOMAIN", "localhost"));
  afterEach(() => vi.unstubAllEnvs());

  it("takes a sign-in's code with the start host's bind cookie, across sites", async () => {
    const code = mintHandoff({ host: HOST, next: "/account", session, bind: "nonce-1" });
    const res = await GET(request(code, { cookie: `${bindCookieName("nonce-1")}=nonce-1`, site: "cross-site" }));
    expect(res.headers.get("location")).toBe(`http://${HOST}/account`);
    expect(sessionSet(res)).toBe(true);
  });

  it("refuses a sign-in's code without the matching bind cookie (login CSRF)", async () => {
    const code = mintHandoff({ host: HOST, next: "/account", session, bind: "nonce-1" });
    const res = await GET(request(code, { cookie: `${bindCookieName("nonce-1")}=other` }));
    expect(res.headers.get("location")).toBe(`http://${HOST}/sign-in?expired=1`);
    expect(sessionSet(res)).toBe(false);
  });

  it("refuses an unbound code from a cross-site page outside the dev domain", async () => {
    vi.stubEnv("LAKE_WEB_DOMAIN", "lake.example");
    const host = "acme.admin.lake.example";
    const code = mintHandoff({ host, next: "/account", session: { ...session, session: { ...session.session, host } } as HandoffSession });
    const req = new NextRequest(`http://${host}/auth/handoff?code=${encodeURIComponent(code)}`, { headers: { host, "sec-fetch-site": "cross-site" } });
    const res = await GET(req);
    expect(res.headers.get("location")).toBe(`http://${host}/sign-in?expired=1`);
  });
});
