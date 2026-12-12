import { isDeploymentName, normalHost, onRequestHost, parseConsoleHost, splitHost, targetOrigin, webDomain } from "./console-host";

const D = "localhost";

describe("parseConsoleHost", () => {
  it("is single-host while LAKE_WEB_DOMAIN is unset", () => {
    expect(parseConsoleHost("platform.localhost:3470", null)).toEqual({ kind: "single" });
    expect(webDomain(undefined)).toBeNull();
    expect(webDomain("  ")).toBeNull();
    expect(webDomain(" Lake.Example.Test. ")).toBe("lake.example.test");
  });

  it("reads the platform, account and workspace hosts", () => {
    expect(parseConsoleHost("platform.localhost:3470", D)).toEqual({ kind: "platform" });
    expect(parseConsoleHost("dev.admin.localhost:3470", D)).toEqual({ kind: "account", account: "dev" });
    expect(parseConsoleHost("acme-eu.admin.localhost", D)).toEqual({ kind: "account", account: "acme-eu" });
    expect(parseConsoleHost("analytics-x7k2qp.localhost:3470", D)).toEqual({ kind: "workspace", deployment: "analytics-x7k2qp" });
  });

  it("ignores case and port", () => {
    expect(parseConsoleHost("PLATFORM.LocalHost:9999", D)).toEqual({ kind: "platform" });
    expect(parseConsoleHost("Dev.Admin.localhost", D)).toEqual({ kind: "account", account: "dev" });
    expect(parseConsoleHost("Analytics-X7K2QP.localhost:3470", D)).toEqual({ kind: "workspace", deployment: "analytics-x7k2qp" });
  });

  it("treats the bare domain and hosts outside it as bare", () => {
    expect(parseConsoleHost("localhost:3470", D)).toEqual({ kind: "bare" });
    expect(parseConsoleHost("LOCALHOST", D)).toEqual({ kind: "bare" });
    expect(parseConsoleHost("127.0.0.1:3470", D)).toEqual({ kind: "bare" });
    expect(parseConsoleHost("[::1]:3470", D)).toEqual({ kind: "bare" });
    expect(parseConsoleHost("evil-localhost:3470", D)).toEqual({ kind: "bare" });
    expect(parseConsoleHost(null, D)).toEqual({ kind: "bare" });
  });

  it("never serves a console on a reserved or malformed first label", () => {
    for (const label of ["admin", "www", "api", "auth", "static", "docs"]) {
      expect(parseConsoleHost(`${label}.localhost:3470`, D)).toEqual({ kind: "unknown" });
    }
    for (const host of ["a.b.localhost", "ab.localhost", "-ws.localhost", "ws-.localhost", "a_b.localhost", "x.y.admin.localhost", "Bad_Acct.admin.localhost", ".admin.localhost"]) {
      expect(parseConsoleHost(host, D)).toEqual({ kind: "unknown" });
    }
  });

  it("works under a deeper domain", () => {
    const domain = "lake.example.test";
    expect(parseConsoleHost("platform.lake.example.test", domain)).toEqual({ kind: "platform" });
    expect(parseConsoleHost("acme.admin.lake.example.test:443", domain)).toEqual({ kind: "account", account: "acme" });
    expect(parseConsoleHost("sales-eu.lake.example.test", domain)).toEqual({ kind: "workspace", deployment: "sales-eu" });
    expect(parseConsoleHost("example.test", domain)).toEqual({ kind: "bare" });
  });
});

describe("host helpers", () => {
  it("validates deployment names as createWorkspace does", () => {
    expect(isDeploymentName("abc")).toBe(true);
    expect(isDeploymentName("a".repeat(40))).toBe(true);
    expect(isDeploymentName("a".repeat(41))).toBe(false);
    expect(isDeploymentName("platform")).toBe(false);
    expect(isDeploymentName("ab")).toBe(false);
  });

  it("splits ports, builds console origins and same-host URLs", () => {
    expect(splitHost("Dev.Admin.localhost:3470")).toEqual({ hostname: "dev.admin.localhost", port: ":3470" });
    expect(splitHost("[::1]:3470")).toEqual({ hostname: "[::1]", port: ":3470" });
    expect(normalHost("WS-1.localhost:3470")).toBe("ws-1.localhost:3470");
    expect(targetOrigin({ kind: "account", account: "acme" }, D, "http:", "ws-1.localhost:3470")).toBe("http://acme.admin.localhost:3470");
    expect(targetOrigin({ kind: "platform" }, D, "https:", "localhost")).toBe("https://platform.localhost");
    expect(onRequestHost("/w/a?x=1", "http:", "ws-1.localhost:3470").href).toBe("http://ws-1.localhost:3470/w/a?x=1");
  });
});
