import { consumeHandoff } from "@/lib/hosts/handoff";
import { http, HttpResponse } from "msw";
import type { HostRequest } from "@/lib/hosts/host-session";
import { server } from "@/test/msw/server";
import { completeAccount, completeStaff } from "./sso-complete";
import { openPending, PENDING_COOKIE } from "./sso-flow";
import { ACCOUNT_COOKIE, openAccount, STAFF_COOKIE } from "./sso-session";

// The end of a sign-in against a fake metastore: exchangeToken,
// listSignInAccounts and getCurrentPrincipal.
const b64 = (v: unknown) => Buffer.from(JSON.stringify(v)).toString("base64url");
const jwt = (claims: Record<string, unknown>) => `${b64({ alg: "ES256" })}.${b64(claims)}.sig`;
const tokens = { idToken: jwt({ sub: "kc-1", email: "alice@acme.lake.example" }), refreshToken: "refresh-1" };

type Directory = Record<string, { admin: boolean; workspaces: { name: string; deployment_name: string }[] }>;

function metastore(accounts: string[], dir: Directory) {
  const exchanged: string[] = [];
  server.use(
    http.post("*/api/1.0/unity-control/auth/accounts", () => HttpResponse.json({ accounts: accounts.map((name) => ({ name, deployment_mode: "saas" })) })),
    http.post("*/api/1.0/unity-control/auth/tokens", async ({ request }) => {
      const f = new URLSearchParams(await request.text());
      const account = f.get("account") ?? JSON.parse(Buffer.from(f.get("subject_token")!.split(".")[1]!, "base64url").toString()).acct;
      exchanged.push(`${f.get("subject_token_type")!.split(":").pop()} ${account} ${f.get("workspace") ?? "-"} ${f.get("audience") ?? ""}`);
      const sub = f.get("audience") === "noddle-lake-platform" ? "root" : "user-1";
      return HttpResponse.json({ access_token: jwt({ sub, acct: account, ws: f.get("workspace") }), expires_in: 1800 });
    }),
    http.get("*/api/1.0/lake/me", ({ request }) => {
      const claims = JSON.parse(Buffer.from(request.headers.get("authorization")!.split(".")[1]!, "base64url").toString());
      const d = dir[claims.acct as string] ?? { admin: false, workspaces: [] };
      return HttpResponse.json({ name: "alice", account_admin: d.admin, workspaces: d.workspaces.map((w, i) => ({ id: `w${i}`, level: "MEMBER", ...w })) });
    }),
  );
  return exchanged;
}

const bare: HostRequest = { host: { kind: "bare" }, domain: "localhost", requestHost: "localhost:3470", protocol: "http:" };
const single: HostRequest = { host: { kind: "single" }, domain: null, requestHost: "localhost:3470", protocol: "http:" };

describe("completing a sign-in", () => {
  beforeEach(() => vi.stubEnv("LAKE_WEB_DOMAIN", "localhost"));
  afterEach(() => vi.unstubAllEnvs());

  it("on an account host lands in that account's console through a handoff", async () => {
    const exchanged = metastore(["acme"], { acme: { admin: true, workspaces: [] } });
    const start = { host: "acme.admin.localhost:3470", console: "account" as const, next: "/account/identity", bind: "b1" };
    const out = await completeAccount(bare, start, tokens);
    expect(out.ok && out.location).toMatch(/^http:\/\/acme\.admin\.localhost:3470\/auth\/handoff\?code=/);
    expect(exchanged).toEqual(["id_token acme - noddle-lake"]);
    const code = new URL(out.ok ? out.location : "http://x").searchParams.get("code") ?? "";
    expect(consumeHandoff(code, "acme.admin.localhost:3470")).toMatchObject({ ok: true, claims: { bind: "b1" } });
  });

  it("without the start host's bind nonce restarts the sign-in on the landing host", async () => {
    metastore(["acme"], { acme: { admin: true, workspaces: [] } });
    const out = await completeAccount(bare, { host: "acme.admin.localhost:3470", console: "account", next: "/account/identity" }, tokens);
    expect(out.ok && out.location).toBe("http://acme.admin.localhost:3470/auth/login?next=%2Faccount%2Fidentity");
  });

  it("on the bare domain with one account restarts the sign-in on its first workspace's host", async () => {
    const exchanged = metastore(["acme"], { acme: { admin: false, workspaces: [{ name: "sales", deployment_name: "sales-x7k2qp" }] } });
    const out = await completeAccount(bare, { host: "localhost:3470", console: "account", next: "/" }, tokens);
    expect(out.ok && out.location).toBe("http://sales-x7k2qp.localhost:3470/auth/login?next=%2Fw%2Fsales");
    expect(exchanged).toEqual(["id_token acme - noddle-lake", "access_token acme sales noddle-lake"]);
  });

  it("on the bare domain with several accounts goes to the account picker", async () => {
    metastore(["acme", "globex"], {});
    const out = await completeAccount(bare, { host: "localhost:3470", console: "account", next: "/" }, tokens);
    expect(out.ok && out.location).toBe("/sign-in/accounts");
    const pending = out.ok && out.cookie?.name === PENDING_COOKIE ? openPending(out.cookie.value) : null;
    expect(pending?.accounts.map((a) => a.name)).toEqual(["acme", "globex"]);
  });

  it("on a workspace host finds the account whose directory holds that workspace", async () => {
    metastore(["acme", "globex"], { globex: { admin: false, workspaces: [{ name: "ops", deployment_name: "ops-9f2k1m" }] } });
    const out = await completeAccount(bare, { host: "ops-9f2k1m.localhost:3470", console: "account", next: "/", bind: "b2" }, tokens);
    expect(out.ok && out.location).toMatch(/^http:\/\/ops-9f2k1m\.localhost:3470\/auth\/handoff/);
    const none = await completeAccount(bare, { host: "other-1a2b3c.localhost:3470", console: "account", next: "/" }, tokens);
    expect(none).toEqual({ ok: false, error: "no-workspace" });
  });

  it("refuses an email no account holds", async () => {
    metastore([], {});
    expect(await completeAccount(bare, { host: "localhost:3470", console: "account", next: "/" }, tokens)).toEqual({ ok: false, error: "no-account" });
  });

  it("sets the cookie on the one host without LAKE_WEB_DOMAIN", async () => {
    vi.stubEnv("LAKE_WEB_DOMAIN", "");
    metastore(["acme"], { acme: { admin: true, workspaces: [] } });
    const out = await completeAccount(single, { host: "localhost:3470", console: "account", next: "/account" }, tokens);
    expect(out.ok && out.location).toBe("/account");
    const cookie = out.ok ? out.cookie : undefined;
    expect(cookie?.name).toBe(ACCOUNT_COOKIE);
    expect(openAccount(cookie?.value, "localhost:3470")).toMatchObject({ principal: "alice", account: "acme", workspace: null, refresh: "refresh-1" });
  });

  it("signs staff in to the platform host only", async () => {
    const exchanged = metastore([], {});
    const out = await completeStaff(bare, { host: "platform.localhost:3470", console: "platform", next: "/platform/accounts", bind: "b3" }, tokens);
    expect(out.ok && out.location).toMatch(/^http:\/\/platform\.localhost:3470\/auth\/handoff/);
    expect(exchanged).toEqual(["id_token undefined - noddle-lake-platform"]);
    const here = await completeStaff(single, { host: "localhost:3470", console: "platform", next: "/account" }, tokens);
    expect(here.ok && [here.location, here.cookie?.name]).toEqual(["/platform", STAFF_COOKIE]);
  });
});
