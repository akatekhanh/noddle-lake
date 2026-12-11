import { routeWorkspace } from "./client";

describe("routeWorkspace", () => {
  it("reads the calling workspace from workspace-console paths only", () => {
    expect(routeWorkspace("/w/sales/catalog/main")).toBe("sales");
    expect(routeWorkspace("/w/a%20b")).toBe("a b");
    expect(routeWorkspace("/account/workspaces")).toBeNull();
    expect(routeWorkspace("/")).toBeNull();
  });
});
