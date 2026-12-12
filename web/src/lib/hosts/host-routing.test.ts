import type { ConsoleHost } from "./console-host";
import { routePage, workspaceOfPath, type PageContext } from "./host-routing";

const alice = { principal: "alice", account: "acme" };
const PLATFORM = "http://platform.localhost:3470";

function page(host: ConsoleHost, path: string, extra: Partial<PageContext> = {}) {
  const url = new URL(path, "http://x");
  return routePage({ host, pathname: url.pathname, search: url.search, session: null, platform: null, workspace: null, platformOrigin: PLATFORM, ...extra });
}

const location = (action: ReturnType<typeof routePage>) => (action.type === "redirect" ? action.location : action.type);

describe("routePage", () => {
  it("changes nothing on a single host", () => {
    expect(page({ kind: "single" }, "/w/sales/catalog")).toEqual({ type: "next" });
  });

  it("keeps the platform host inside /platform with its own session", () => {
    const host: ConsoleHost = { kind: "platform" };
    expect(location(page(host, "/"))).toBe("/platform");
    expect(location(page(host, "/accounts?x=1"))).toBe("/platform/accounts?x=1");
    expect(location(page(host, "/sign-in?next=%2F"))).toBe("/platform/sign-in?next=%2F");
    expect(location(page(host, "/platform/accounts"))).toBe("/platform/sign-in?next=%2Fplatform%2Faccounts");
    expect(page(host, "/platform/sign-in")).toEqual({ type: "next" });
    expect(page(host, "/platform/accounts", { platform: { principal: "staff" } })).toEqual({ type: "next" });
  });

  it("serves the account console on its host and hands workspaces over", () => {
    const host: ConsoleHost = { kind: "account", account: "acme" };
    expect(location(page(host, "/account/workspaces"))).toBe("/sign-in?next=%2Faccount%2Fworkspaces");
    expect(page(host, "/sign-in")).toEqual({ type: "next" });
    expect(page(host, "/account/workspaces", { session: alice })).toEqual({ type: "next" });
    expect(page(host, "/", { session: alice })).toEqual({ type: "next" });
    expect(location(page(host, "/identity", { session: alice }))).toBe("/account/identity");
    expect(page(host, "/w/sales/catalog", { session: alice })).toEqual({
      type: "redirect",
      location: "/auth/go?workspace=sales&next=%2Fw%2Fsales%2Fcatalog",
      crossHost: "account",
    });
    expect(page(host, "/platform/accounts", { session: alice })).toEqual({
      type: "redirect",
      location: `${PLATFORM}/platform/accounts`,
      crossHost: "platform",
    });
  });

  it("serves one workspace on a workspace host", () => {
    const host: ConsoleHost = { kind: "workspace", deployment: "sales-x7k2qp" };
    const own = { session: alice, workspace: "sales" };
    expect(location(page(host, "/w/sales/catalog"))).toBe("/sign-in?next=%2Fw%2Fsales%2Fcatalog");
    expect(page(host, "/w/sales/catalog", own)).toEqual({ type: "next" });
    expect(location(page(host, "/", own))).toBe("/w/sales");
    expect(location(page(host, "/sql?tab=2", own))).toBe("/w/sales/sql?tab=2");
    expect(location(page(host, "/w/ops/jobs", own))).toBe("/auth/go?workspace=ops&next=%2Fw%2Fops%2Fjobs");
    expect(location(page(host, "/account", own))).toBe("/auth/go?to=account&next=%2Faccount");
  });

  it("sends the bare domain to sign-in and platform paths to the platform host", () => {
    const host: ConsoleHost = { kind: "bare" };
    expect(location(page(host, "/"))).toBe("/sign-in");
    expect(location(page(host, "/w/sales"))).toBe("/sign-in?next=%2Fw%2Fsales");
    expect(location(page(host, "/account"))).toBe("/sign-in?next=%2Faccount");
    expect(page(host, "/sign-in")).toEqual({ type: "next" });
    expect(location(page(host, "/platform"))).toBe(`${PLATFORM}/platform`);
  });

  it("answers 404 on a reserved or malformed host", () => {
    expect(page({ kind: "unknown" }, "/")).toEqual({ type: "not-found" });
  });
});

describe("workspaceOfPath", () => {
  it("decodes the workspace segment", () => {
    expect(workspaceOfPath("/w/my%20ws/sql")).toBe("my ws");
    expect(workspaceOfPath("/w/")).toBeNull();
    expect(workspaceOfPath("/account")).toBeNull();
  });
});
