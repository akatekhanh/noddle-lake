import { canonicalPrivilege, coveredByAll, holdsPrivilege, privilegesFor } from "./privileges";

describe("privileges from the business spec", () => {
  it("offers EXTERNAL USE SCHEMA on catalogs and schemas only", () => {
    const names = (type: "catalog" | "schema" | "table") => privilegesFor(type).map((p) => p.name);
    expect(names("catalog")).toContain("EXTERNAL USE SCHEMA");
    expect(names("schema")).toContain("EXTERNAL USE SCHEMA");
    expect(names("table")).not.toContain("EXTERNAL USE SCHEMA");
    expect(names("table")).toEqual(expect.arrayContaining(["SELECT", "MODIFY", "MANAGE", "ALL PRIVILEGES"]));
  });

  it("never counts MANAGE as covered by ALL PRIVILEGES", () => {
    expect(coveredByAll("table").has("MANAGE")).toBe(false);
    expect(coveredByAll("table").has("SELECT")).toBe(true);
  });

  it("normalises the underscore alias", () => {
    expect(canonicalPrivilege("use_catalog")).toBe("USE CATALOG");
  });

  it("reads a privilege from an effective-permissions answer", () => {
    const effective = {
      principal: "ann",
      securable_type: "table",
      full_name: "a.b.c",
      privileges: [{ privilege: "MANAGE", sources: [] }, { privilege: "USE_SCHEMA", sources: [] }],
    };
    expect(holdsPrivilege(effective, "MANAGE")).toBe(true);
    expect(holdsPrivilege(effective, "USE SCHEMA")).toBe(true);
    expect(holdsPrivilege(effective, "SELECT")).toBe(false);
    expect(holdsPrivilege(undefined, "MANAGE")).toBe(false);
  });
});
