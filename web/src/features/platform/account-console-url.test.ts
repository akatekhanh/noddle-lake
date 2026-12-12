import { describe, expect, it } from "vitest";
import { accountConsoleUrl } from "./account-console-url";

const saas = { name: "acme", deployment_mode: "saas" as const };

describe("accountConsoleUrl", () => {
  it("names <account>.admin.<domain> next to the platform host, keeping the port", () => {
    expect(accountConsoleUrl(saas, { protocol: "http:", hostname: "platform.localhost", port: "3470" })).toEqual({
      kind: "host",
      url: "http://acme.admin.localhost:3470",
    });
    expect(accountConsoleUrl({ ...saas, deployment_mode: "hybrid" }, { protocol: "https:", hostname: "Platform.Example.com", port: "" })).toEqual({
      kind: "host",
      url: "https://acme.admin.example.com",
    });
  });

  it("falls back to /account on a single host", () => {
    expect(accountConsoleUrl(saas, { protocol: "http:", hostname: "localhost", port: "3470" })).toEqual({
      kind: "path",
      url: "http://localhost:3470/account",
    });
  });

  it("names no URL for a byoc account", () => {
    expect(accountConsoleUrl({ ...saas, deployment_mode: "byoc" }, { protocol: "http:", hostname: "platform.localhost", port: "3470" })).toEqual({ kind: "byoc" });
  });
});
