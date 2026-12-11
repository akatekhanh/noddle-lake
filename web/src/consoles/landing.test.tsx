import { landingPath } from "./landing";

describe("landingPath", () => {
  it("sends admins to the account console and others to their first workspace", () => {
    expect(landingPath(true, [])).toBe("/account");
    expect(landingPath(false, [{ name: "sales" }, { name: "hr" }])).toBe("/w/sales/catalog");
    expect(landingPath(false, [])).toBeNull();
  });
});
