import { Building } from "lucide-react";
import type { ConsoleArea } from "@/components/kit";
import { PLATFORM_ROOT } from "@/lib/session/console-routing";

// Platform console registry: one entry per architecture.yaml
// web_app.consoles[platform].areas item (guarded by ../areas.test.ts).
// Platform calls go to /api/1.0/platform/*, which the proxy sends with the
// platform session's token only (src/lib/session/console-routing.ts).
export type PlatformAreaId = "accounts";

export { PLATFORM_ROOT };

export const PLATFORM_AREAS: ConsoleArea<PlatformAreaId>[] = [
  { id: "accounts", label: "Accounts", path: "accounts", icon: Building, group: "Platform", layout: "padded", ready: true },
];
