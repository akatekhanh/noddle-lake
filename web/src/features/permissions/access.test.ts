import type { EffectivePermissions, SecurableType } from "@/lib/api/types";
import { askLine, cuePrivileges, deriveAccess, effectivePrivileges, missingReason, servesEffective } from "./access";

type Source = EffectivePermissions["privileges"][number]["sources"][number];

function answer(type: SecurableType, fullName: string, privileges: string[], sources: Source[] = []): EffectivePermissions {
  return { principal: "me", securable_type: type, full_name: fullName, privileges: privileges.map((privilege) => ({ privilege, sources })) };
}

const TABLE = "demo.sales.orders";

describe("effectivePrivileges", () => {
  it("expands ALL PRIVILEGES to what it covers on the type, never MANAGE or READ METADATA", () => {
    const held = effectivePrivileges("table", ["ALL PRIVILEGES"]);
    expect(held.has("SELECT")).toBe(true);
    expect(held.has("MODIFY")).toBe(true);
    expect(held.has("MANAGE")).toBe(false);
    expect(held.has("READ METADATA")).toBe(false);
    expect(held.has("ALL PRIVILEGES")).toBe(false);
  });

  it("does not let ALL PRIVILEGES confer EXTERNAL USE SCHEMA on a catalog", () => {
    const held = effectivePrivileges("catalog", ["ALL_PRIVILEGES"]);
    expect(held.has("USE CATALOG")).toBe(true);
    expect(held.has("CREATE SCHEMA")).toBe(true);
    expect(held.has("EXTERNAL USE SCHEMA")).toBe(false);
  });

  it("drops a privilege whose usage requirement on the same object is missing", () => {
    // SELECT on a catalog needs USE CATALOG and USE SCHEMA on it.
    expect(effectivePrivileges("catalog", ["SELECT", "USE CATALOG"]).has("SELECT")).toBe(false);
    expect(effectivePrivileges("catalog", ["SELECT", "USE CATALOG", "USE SCHEMA"]).has("SELECT")).toBe(true);
    // CREATE SCHEMA needs USE CATALOG.
    expect(effectivePrivileges("catalog", ["CREATE SCHEMA"]).has("CREATE SCHEMA")).toBe(false);
    // CREATE TABLE on a schema needs USE SCHEMA there (USE CATALOG is the server's to check).
    expect(effectivePrivileges("schema", ["CREATE TABLE"]).has("CREATE TABLE")).toBe(false);
    expect(effectivePrivileges("schema", ["CREATE TABLE", "USE SCHEMA"]).has("CREATE TABLE")).toBe(true);
  });

  it("follows the requirement chain (MODIFY needs SELECT needs USE SCHEMA)", () => {
    const held = effectivePrivileges("schema", ["MODIFY", "SELECT"]);
    expect(held.has("SELECT")).toBe(false);
    expect(held.has("MODIFY")).toBe(false);
  });

  it("gives the owner MANAGE but no data access", () => {
    const held = effectivePrivileges("table", [], true);
    expect(held.has("MANAGE")).toBe(true);
    expect(held.has("SELECT")).toBe(false);
  });
});

describe("deriveAccess", () => {
  it("reads a SELECT holder as full access", () => {
    const access = deriveAccess({ type: "table", fullName: TABLE, effective: answer("table", TABLE, ["SELECT"]) });
    expect(access.standing).toBe("full");
    expect(access.can.select).toBe(true);
    expect(access.can.modify).toBe(false);
    expect(access.browseOnly).toBe(false);
  });

  it("reads MANAGE without SELECT as no data access", () => {
    const access = deriveAccess({ type: "table", fullName: TABLE, effective: answer("table", TABLE, ["MANAGE"]) });
    expect(access.standing).toBe("no-data");
    expect(access.can.manage).toBe(true);
    expect(access.can.select).toBe(false);
    expect(missingReason(access, "SELECT")).toBe(
      "Needs SELECT on table demo.sales.orders (with USE CATALOG and USE SCHEMA on its parents). MANAGE and ownership give no data access.",
    );
  });

  it("reads READ METADATA alone as browse only", () => {
    const access = deriveAccess({ type: "table", fullName: TABLE, effective: answer("table", TABLE, ["READ METADATA"]) });
    expect(access.standing).toBe("browse");
    expect(access.browseOnly).toBe(true);
    expect(access.can.select).toBe(false);
  });

  it("detects ownership from an OWNERSHIP source on the object itself only", () => {
    const own = { kind: "OWNERSHIP" as const, securable_type: "table", full_name: TABLE };
    const parent = { kind: "OWNERSHIP" as const, securable_type: "schema", full_name: "demo.sales" };
    expect(deriveAccess({ type: "table", fullName: TABLE, effective: answer("table", TABLE, ["MANAGE"], [own]) }).owner).toBe(true);
    expect(deriveAccess({ type: "table", fullName: TABLE, effective: answer("table", TABLE, ["MANAGE"], [parent]) }).owner).toBe(false);
  });

  it("keeps a browse_only object browse-only while its permissions load", () => {
    const loading = deriveAccess({ type: "catalog", fullName: "demo", browseOnly: true });
    expect(loading.known).toBe(false);
    expect(loading.standing).toBe("browse");
    expect(deriveAccess({ type: "catalog", fullName: "demo" }).standing).toBe("unknown");
  });

  it("reads a catalog without USE CATALOG as browse only", () => {
    const access = deriveAccess({ type: "catalog", fullName: "demo", effective: answer("catalog", "demo", ["BROWSE", "READ METADATA"]) });
    expect(access.standing).toBe("browse");
    expect(missingReason(access, "CREATE SCHEMA")).toBe("Needs USE CATALOG and CREATE SCHEMA on catalog demo.");
  });
});

describe("cues and reasons", () => {
  it("lists the held privileges of a table in matrix order", () => {
    const access = deriveAccess({ type: "table", fullName: TABLE, effective: answer("table", TABLE, ["MANAGE", "MODIFY", "SELECT"]) });
    expect(cuePrivileges(access)).toEqual(["SELECT", "MODIFY", "MANAGE"]);
    expect(missingReason(access, "SELECT")).toBeNull();
  });

  it("says it is still checking while unknown", () => {
    expect(missingReason(deriveAccess({ type: "table", fullName: TABLE }), "SELECT")).toBe("Checking your access...");
  });

  it("names the owner to ask", () => {
    expect(askLine("admin", "table")).toBe("Ask its owner admin or a catalog admin.");
    expect(askLine(undefined, "catalog")).toBe("Ask its owner or a metastore admin.");
  });
});

describe("schema objects (G1)", () => {
  it("serves volumes, functions and models but not credentials", () => {
    for (const type of ["volume", "function", "registered_model"] as const) expect(servesEffective(type)).toBe(true);
    expect(servesEffective("storage_credential")).toBe(false);
  });

  it("reads a volume holder's chips and a missing WRITE VOLUME", () => {
    const access = deriveAccess({ type: "volume", fullName: "demo.raw.landing", effective: answer("volume", "demo.raw.landing", ["READ VOLUME"]) });
    expect(access.standing).toBe("full");
    expect(cuePrivileges(access)).toEqual(["READ VOLUME"]);
    expect(missingReason(access, "WRITE VOLUME")).toBe("Needs WRITE VOLUME on volume demo.raw.landing (with USE CATALOG and USE SCHEMA on its parents).");
  });

  it("reads a model owner as holding MANAGE, and EXECUTE as its data privilege", () => {
    const model = "demo.ml.churn";
    const own: Source = { kind: "OWNERSHIP", securable_type: "registered_model", full_name: model };
    const owner = deriveAccess({ type: "registered_model", fullName: model, effective: answer("registered_model", model, ["EXECUTE", "CREATE MODEL VERSION"], [own]) });
    expect(owner.owner).toBe(true);
    expect(owner.can.createModelVersion).toBe(true);
    expect(cuePrivileges(owner)).toEqual(["EXECUTE", "CREATE MODEL VERSION", "MANAGE"]);
    const manager = deriveAccess({ type: "function", fullName: "demo.ml.score", effective: answer("function", "demo.ml.score", ["MANAGE"]) });
    expect(manager.standing).toBe("no-data");
    expect(missingReason(manager, "EXECUTE")).toContain("MANAGE and ownership give no data access.");
  });
});
