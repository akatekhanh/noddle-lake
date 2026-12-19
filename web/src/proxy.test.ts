import { http, HttpResponse } from "msw";
import { NextRequest } from "next/server";
import { sealAccount, sealStaff } from "@/lib/session/sso-session";
import { server } from "@/test/msw/server";
import { proxy } from "./proxy";

// The proxy itself: which Authorization header reaches the metastore and
// where console pages without the right session kind are sent. The dev
// cookies count only with LAKE_WEB_DEV_SIGN_IN=1.
function request(path: string, cookies: Record<string, string>, headers: Record<string, string> = {}, origin = "http://localhost:3470") {
  const cookie = Object.entries(cookies)
    .map(([name, value]) => `${name}=${value}`)
    .join("; ");
  const url = new URL(path, origin);
  return new NextRequest(url, { headers: { host: url.host, ...headers, ...(cookie ? { cookie } : {}) } });
}

const forwardedAuthorization = (response: Response) => response.headers.get("x-middleware-request-authorization");
const location = (response: Response) => response.headers.get("location");

describe("proxy with the dev sign-in", () => {
  beforeEach(() => vi.stubEnv("LAKE_WEB_DEV_SIGN_IN", "1"));
  afterEach(() => vi.unstubAllEnvs());

  it("forwards account and workspace tokens that name the account", async () => {
    const cookies = { lake_dev_principal: "alice@acme" };
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/workspaces", cookies, { "x-lake-workspace": "-" })))).toBe("Bearer dev:alice@acme/");
    expect(forwardedAuthorization(await proxy(request("/api/2.1/unity-catalog/catalogs", cookies, { "x-lake-workspace": "sales" })))).toBe(
      "Bearer dev:alice@acme/sales",
    );
  });

  it("forwards the platform token on platform operations and drops the browser's own header", async () => {
    const response = await proxy(
      request("/api/1.0/platform/accounts", { lake_dev_principal: "alice@acme", lake_dev_platform: "staff" }, { authorization: "Bearer forged" }),
    );
    expect(forwardedAuthorization(response)).toBe("Bearer devplatform:staff");
    expect(response.headers.get("x-middleware-rewrite")).toContain("/api/1.0/platform/accounts");
  });

  it("sends no token to platform operations from an account session", async () => {
    const response = await proxy(request("/api/1.0/platform/accounts", { lake_dev_principal: "alice@acme" }, { authorization: "Bearer forged" }));
    expect(forwardedAuthorization(response)).toBeNull();
  });

  it("redirects each console to its own sign-in", async () => {
    const platformOnly = await proxy(request("/account/workspaces", { lake_dev_platform: "staff" }));
    expect(new URL(location(platformOnly)!).pathname).toBe("/sign-in");
    const accountOnly = await proxy(request("/platform/accounts", { lake_dev_principal: "alice" }));
    expect(new URL(location(accountOnly)!).pathname).toBe("/platform/sign-in");
    expect(location(await proxy(request("/platform/sign-in", {})))).toBeNull();
    expect(location(await proxy(request("/sign-in", {})))).toBeNull();
  });

  it("refuses a malformed workspace header", async () => {
    const response = await proxy(request("/api/1.0/lake/me", { lake_dev_principal: "alice" }, { "x-lake-workspace": "a/b" }));
    expect(response.status).toBe(400);
  });
});

describe("proxy with one host per console (LAKE_WEB_DOMAIN)", () => {
  beforeEach(() => {
    vi.stubEnv("LAKE_WEB_DOMAIN", "localhost");
    vi.stubEnv("LAKE_ACCOUNT_NAME", "dev");
    vi.stubEnv("LAKE_WEB_DEV_SIGN_IN", "1");
  });
  afterEach(() => vi.unstubAllEnvs());

  const PLATFORM = "http://platform.localhost:3470";
  const ACME = "http://acme.admin.localhost:3470";
  const SALES = "http://sales-x7k2qp.localhost:3470";

  function directory(account: string, workspaces: { name: string; deployment_name: string }[]) {
    server.use(
      http.get("*/api/1.0/lake/me", ({ request: r }) => {
        const token = r.headers.get("authorization") ?? "";
        return token.endsWith(`@${account}/`)
          ? HttpResponse.json({ account_admin: false, workspaces: workspaces.map((w, i) => ({ id: `id-${i}`, level: "MEMBER", ...w })) })
          : HttpResponse.json({ account_admin: false, workspaces: [] });
      }),
    );
  }

  it("keeps the platform host to the platform session and the platform API", async () => {
    const both = { lake_dev_principal: "alice@acme", lake_dev_platform: "staff" };
    expect(forwardedAuthorization(await proxy(request("/api/1.0/platform/accounts", both, {}, PLATFORM)))).toBe("Bearer devplatform:staff");
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/me", both, {}, PLATFORM)))).toBeNull();
    expect(location(await proxy(request("/", {}, {}, PLATFORM)))).toBe(`${PLATFORM}/platform`);
    expect(location(await proxy(request("/sign-in", {}, {}, PLATFORM)))).toBe(`${PLATFORM}/platform/sign-in`);
  });

  it("uses an account session only on its own account's host", async () => {
    const acme = { lake_dev_principal: "alice@acme" };
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/account/workspaces", acme, { "x-lake-workspace": "-" }, ACME)))).toBe(
      "Bearer dev:alice@acme/",
    );
    const other = { lake_dev_principal: "alice@globex" };
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/account/workspaces", other, {}, ACME)))).toBeNull();
    expect(location(await proxy(request("/account/workspaces", other, {}, ACME)))).toBe(`${ACME}/sign-in?next=%2Faccount%2Fworkspaces`);
    expect(location(await proxy(request("/identity", acme, {}, ACME)))).toBe(`${ACME}/account/identity`);
  });

  it("sends a workspace link from the account host through /auth/go, and the client router to a full page load", async () => {
    const acme = { lake_dev_principal: "alice@acme" };
    expect(location(await proxy(request("/w/sales/catalog", acme, {}, ACME)))).toBe(`${ACME}/auth/go?workspace=sales&next=%2Fw%2Fsales%2Fcatalog`);
    const routerFetch = await proxy(request("/w/sales/catalog", acme, { rsc: "1" }, ACME));
    expect(routerFetch.status).toBe(200);
    expect(location(routerFetch)).toBeNull();
    expect(routerFetch.headers.get("content-type")).toContain("text/html");
  });

  it("serves a workspace host only to a session of that workspace's account", async () => {
    directory("acme", [{ name: "sales", deployment_name: "sales-x7k2qp" }]);
    const acme = { lake_dev_principal: "alice@acme" };
    expect(location(await proxy(request("/", acme, {}, SALES)))).toBe(`${SALES}/w/sales`);
    expect((await proxy(request("/w/sales/sql", acme, {}, SALES))).headers.get("x-middleware-next")).toBe("1");
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/statements", acme, { "x-lake-workspace": "sales" }, SALES)))).toBe(
      "Bearer dev:alice@acme/sales",
    );
    const other = await proxy(request("/api/1.0/lake/statements", acme, { "x-lake-workspace": "ops" }, SALES));
    expect(other.status).toBe(403);

    const globex = { lake_dev_principal: "mallory@globex" };
    expect(location(await proxy(request("/w/sales/sql", globex, {}, SALES)))).toBe(`${SALES}/sign-in?next=%2Fw%2Fsales%2Fsql`);
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/me", globex, { "x-lake-workspace": "sales" }, SALES)))).toBeNull();
  });

  it("answers 404 on a reserved host and serves only sign-in on the bare domain", async () => {
    expect((await proxy(request("/", {}, {}, "http://www.localhost:3470"))).status).toBe(404);
    expect(location(await proxy(request("/", {}, {}, "http://localhost:3470")))).toBe("http://localhost:3470/sign-in");
    expect((await proxy(request("/w/sales", {}, {}, "http://localhost:3470"))).status).toBe(404);
  });
});

describe("proxy with identity-provider sessions", () => {
  const HOUR = 3_600_000;
  const sso = (host: string, workspace: string | null, token = "eyJ.acct.sig") => ({
    host,
    principal: "alice",
    account: "acme",
    workspace,
    token,
    exp: Date.now() + HOUR,
    refresh: "refresh-1",
  });
  afterEach(() => vi.unstubAllEnvs());

  it("ignores dev cookies unless LAKE_WEB_DEV_SIGN_IN=1", async () => {
    const response = await proxy(request("/api/1.0/lake/me", { lake_dev_principal: "alice@acme", lake_dev_platform: "staff" }));
    expect(forwardedAuthorization(response)).toBeNull();
    expect(new URL(location(await proxy(request("/account", { lake_dev_principal: "alice@acme" })))!).pathname).toBe("/sign-in");
  });

  it("sends the platform token, re-scoped for another workspace", async () => {
    const asked: string[] = [];
    server.use(
      http.post("*/api/1.0/unity-control/auth/tokens", async ({ request: r }) => {
        const form = new URLSearchParams(await r.text());
        asked.push(`${form.get("subject_token")} -> ${form.get("workspace") ?? "-"}`);
        return HttpResponse.json({ access_token: `eyJ.ws-${form.get("workspace")}.sig`, issued_token_type: "x", token_type: "Bearer", expires_in: 1800 });
      }),
    );
    const cookies = { lake_session: sealAccount(sso("localhost:3470", null)) };
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/workspaces", cookies, { "x-lake-workspace": "-" })))).toBe("Bearer eyJ.acct.sig");
    for (let i = 0; i < 2; i++) {
      const r = await proxy(request("/api/2.1/unity-catalog/catalogs", cookies, { "x-lake-workspace": "sales" }));
      expect(forwardedAuthorization(r)).toBe("Bearer eyJ.ws-sales.sig");
    }
    expect(asked).toEqual(["eyJ.acct.sig -> sales"]);
  });

  it("answers the metastore's refusal when the workspace is not the principal's", async () => {
    server.use(
      http.post("*/api/1.0/unity-control/auth/tokens", () =>
        HttpResponse.json({ error_code: "PERMISSION_DENIED", message: "PERMISSION_DENIED: not assigned" }, { status: 403 }),
      ),
    );
    const cookies = { lake_session: sealAccount(sso("localhost:3470", null, "eyJ.other.sig")) };
    const response = await proxy(request("/api/2.1/unity-catalog/catalogs", cookies, { "x-lake-workspace": "ops" }));
    expect(response.status).toBe(403);
  });

  it("opens a session only on the host it was set on", async () => {
    const cookies = { lake_session: sealAccount(sso("acme.admin.localhost:3470", null)) };
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/me", cookies, { "x-lake-workspace": "-" })))).toBeNull();
  });

  it("keeps the staff session to the platform API", async () => {
    const staff = { host: "localhost:3470", principal: "root", token: "eyJ.staff.sig", exp: Date.now() + HOUR, refresh: "r" };
    const cookies = { lake_platform_session: sealStaff(staff) };
    expect(forwardedAuthorization(await proxy(request("/api/1.0/platform/accounts", cookies)))).toBe("Bearer eyJ.staff.sig");
    expect(forwardedAuthorization(await proxy(request("/api/1.0/lake/me", cookies)))).toBeNull();
    expect(location(await proxy(request("/platform/accounts", cookies)))).toBeNull();
  });

  it("serves a workspace host to the session set there for its workspace", async () => {
    vi.stubEnv("LAKE_WEB_DOMAIN", "localhost");
    const SALES = "http://sales-x7k2qp.localhost:3470";
    const cookies = { lake_session: sealAccount(sso("sales-x7k2qp.localhost:3470", "sales", "eyJ.sales.sig")) };
    expect(location(await proxy(request("/", cookies, {}, SALES)))).toBe(`${SALES}/w/sales`);
    const call = await proxy(request("/api/1.0/lake/statements", cookies, { "x-lake-workspace": "sales" }, SALES));
    expect(forwardedAuthorization(call)).toBe("Bearer eyJ.sales.sig");
    expect((await proxy(request("/api/1.0/lake/statements", cookies, { "x-lake-workspace": "ops" }, SALES))).status).toBe(403);
  });
});
