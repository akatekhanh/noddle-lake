import { contract } from "@/generated/contract";
import { ACCOUNT_AREAS, ACCOUNT_ROOT } from "./account/areas";
import { PLATFORM_AREAS, PLATFORM_ROOT } from "./platform/areas";
import { WORKSPACE_AREAS } from "./workspace/areas";
import { PLANNED_AREAS } from "./workspace/products";

function contractAreas(id: string) {
  const console = contract.consoles.find((c) => c.id === id)!;
  return { root: console.routeRoot, ids: console.areas.map((a) => a.id).sort() };
}

describe("console registries", () => {
  it("has one workspace-console entry (built or planned) per contract area", () => {
    expect([...WORKSPACE_AREAS, ...PLANNED_AREAS].map((a) => a.id).sort()).toEqual(contractAreas("workspace").ids);
    expect(contractAreas("workspace").root).toBe("/w/[workspace]");
  });

  it("has one account-console entry per contract area", () => {
    expect(ACCOUNT_AREAS.map((a) => a.id).sort()).toEqual(contractAreas("account").ids);
    expect(contractAreas("account").root).toBe(ACCOUNT_ROOT);
  });

  it("has one platform-console entry per contract area", () => {
    expect(PLATFORM_AREAS.map((a) => a.id).sort()).toEqual(contractAreas("platform").ids);
    expect(contractAreas("platform").root).toBe(PLATFORM_ROOT);
  });
});
