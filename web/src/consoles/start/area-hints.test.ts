import { ACCOUNT_AREAS } from "../account/areas";
import { PLATFORM_AREAS } from "../platform/areas";
import { WORKSPACE_AREAS } from "../workspace/areas";
import { ACCOUNT_HINTS, PLATFORM_HINTS, WORKSPACE_HINTS } from "./area-hints";

describe("area hints", () => {
  it.each([
    ["workspace", WORKSPACE_AREAS, WORKSPACE_HINTS],
    ["account", ACCOUNT_AREAS, ACCOUNT_HINTS],
    ["platform", PLATFORM_AREAS, PLATFORM_HINTS],
  ] as const)("gives every ready %s area a short line", (_, areas, hints) => {
    for (const area of areas.filter((a) => a.ready)) {
      const hint = (hints as Record<string, string>)[area.id];
      expect(hint, area.id).toBeTruthy();
      expect(hint!.length, area.id).toBeLessThanOrEqual(60);
    }
  });
});
