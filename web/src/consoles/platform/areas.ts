import { Building, Coins, LifeBuoy, Receipt, ServerCog, UserCog } from "lucide-react";
import type { ConsoleArea } from "@/components/kit";
import { PLATFORM_ROOT } from "@/lib/session/console-routing";

// Platform console registry: one entry per architecture.yaml
// web_app.consoles[platform].areas item (guarded by ../areas.test.ts).
// Platform calls go to /api/1.0/platform/*, which the proxy sends with the
// platform session's token only (src/lib/session/console-routing.ts).
export type PlatformAreaId = "accounts" | "billing" | "cost" | "fleet" | "support" | "staff";

export { PLATFORM_ROOT };

export const PLATFORM_AREAS: ConsoleArea<PlatformAreaId>[] = [
  { id: "accounts", label: "Accounts", path: "accounts", icon: Building, group: "Platform", layout: "padded", ready: true },
  { id: "billing", label: "Billing", path: "billing", icon: Receipt, group: "Business", layout: "padded", ready: true },
  { id: "cost", label: "Cost", path: "cost", icon: Coins, group: "Business", layout: "padded", ready: true },
  { id: "fleet", label: "Fleet", path: "fleet", icon: ServerCog, group: "Operations", layout: "padded", ready: true },
  { id: "support", label: "Support", path: "support", icon: LifeBuoy, group: "Operations", layout: "padded", ready: true },
  { id: "staff", label: "Staff", path: "staff", icon: UserCog, group: "Operations", layout: "padded", ready: true },
];
