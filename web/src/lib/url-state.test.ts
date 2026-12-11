import { applyPatch } from "./url-state";

describe("applyPatch", () => {
  it("sets, replaces and removes keys in one step", () => {
    expect(applyPatch("?tab=columns&drawer=mask", { tab: "permissions", drawer: null })).toBe("?tab=permissions");
    expect(applyPatch("", { page: "2" })).toBe("?page=2");
    expect(applyPatch("?q=x", { q: "" })).toBe("");
  });
});
