import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import data from "./dev-personas.json";
import { DEV_PERSONAS, personaKey, personaTarget, personasFor } from "./dev-personas";
import { isValidAccountName, isValidName } from "./dev-token";

describe("dev personas", () => {
  it("every persona of the file carries a dev-token name and a known zone", () => {
    for (const p of data.personas) {
      expect(isValidName(p.principal)).toBe(true);
      expect(p.account === null || isValidAccountName(p.account)).toBe(true);
      expect(["platform", "account", "workspace"]).toContain(p.zone);
    }
    expect(DEV_PERSONAS).toHaveLength(data.personas.filter((p) => !("signIn" in p) || p.signIn !== false).length);
  });

  it("keys are unique", () => {
    const keys = DEV_PERSONAS.map(personaKey);
    expect(new Set(keys).size).toBe(keys.length);
  });

  it("filters by zone and leaves out service principals", () => {
    expect(personasFor(["platform"]).map((p) => p.principal)).toEqual(["platform"]);
    const console = personasFor(["account", "workspace"]).map((p) => p.principal);
    expect(console).toContain("analyst");
    expect(console).not.toContain("sp-etl");
    expect(console).not.toContain("platform");
  });

  it("opens a workspace persona's workspace unless the page has its own target", () => {
    const analyst = DEV_PERSONAS.find((p) => p.principal === "analyst")!;
    const outsider = DEV_PERSONAS.find((p) => p.principal === "outsider")!;
    expect(personaTarget(analyst, "/")).toBe("/w/analytics");
    expect(personaTarget(analyst, "/w/analytics/sql")).toBe("/w/analytics/sql");
    expect(personaTarget(outsider, "/")).toBe("/");
  });

  it(".env.example lists every persona and the admin lists name the config personas", () => {
    const example = readFileSync(resolve(__dirname, "../../../../.env.example"), "utf8");
    const block = example.slice(example.indexOf("# Dev users:"));
    for (const p of data.personas) {
      if (p.zone === "platform") continue; // named by LAKE_PLATFORM_ADMINS, not listed
      expect(block).toMatch(new RegExp(`\\b${p.principal}\\b`));
    }
    const accountAdmins = /^LAKE_ACCOUNT_ADMINS=(.*)$/m.exec(example)?.[1].split(",") ?? [];
    expect(accountAdmins).toEqual(expect.arrayContaining(["admin", "ops-admin"]));
  });
});
