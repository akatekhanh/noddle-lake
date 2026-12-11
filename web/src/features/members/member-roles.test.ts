import { addChange, levelChange, levelOf, removeChange } from "./member-roles";

describe("workspace member roles", () => {
  it("shows one level per principal", () => {
    expect(levelOf({ principal: "ann", roles: ["MEMBER"] })).toBe("MEMBER");
    expect(levelOf({ principal: "ann", roles: ["MEMBER", "WORKSPACE_ADMIN"] })).toBe("WORKSPACE_ADMIN");
  });

  it("builds the role changes for add, level and remove", () => {
    expect(addChange("bob", "MEMBER")).toEqual({ principal: "bob", add: ["MEMBER"] });
    expect(levelChange({ principal: "bob", roles: ["MEMBER"] }, "WORKSPACE_ADMIN")).toEqual({ principal: "bob", add: ["WORKSPACE_ADMIN"] });
    expect(levelChange({ principal: "bob", roles: ["WORKSPACE_ADMIN"] }, "MEMBER")).toEqual({
      principal: "bob",
      add: ["MEMBER"],
      remove: ["WORKSPACE_ADMIN"],
    });
    expect(removeChange({ principal: "bob", roles: ["MEMBER", "WORKSPACE_ADMIN"] })).toEqual({
      principal: "bob",
      remove: ["MEMBER", "WORKSPACE_ADMIN"],
    });
  });
});
