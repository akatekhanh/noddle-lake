import { http, HttpResponse } from "msw";
import { NextRequest } from "next/server";
import { server } from "@/test/msw/server";
import { proxy } from "./proxy";

// The proxy itself: which Authorization header reaches the metastore and
// where console pages without the right session kind are sent.
function request(path: string, cookies: Record<string, string>, headers: Record<string, string> = {}, origin = "http://localhost:3470") {
  const cookie = Object.entries(cookies)
    .map(([name, value]) => `${name}=${value}`)
    .join("; ");
  const url = new URL(path, origin);
  return new NextRequest(url, { headers: { host: url.host, ...headers, ...(cookie ? { cookie } : {}) } });
}

const forwardedAuthorization = (response: Response) => response.headers.get("x-middleware-request-authorization");
const location = (response: Response) => response.headers.get("location");

describe("proxy", () => {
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
