import { Building2, Server, Users } from "lucide-react";
import type { ConsoleArea } from "@/components/kit";
import { contract } from "@/generated/contract";

// Account console registry: one entry per architecture.yaml
// web_app.consoles[account].areas item (guarded by areas.test.ts).
// To build an area: set `ready: true`, replace
// src/app/account/<path>/page.tsx (now a placeholder) with the real page,
// and put its code in src/features/account/<id>/. Account calls are
// account-level: pass `accountLevel` (src/lib/api/client.ts) in endpoints.
export type AccountAreaId = "workspaces" | "identity" | "data_planes";

export const ACCOUNT_ROOT = "/account";

export const ACCOUNT_AREAS: ConsoleArea<AccountAreaId>[] = [
  { id: "workspaces", label: "Workspaces", path: "workspaces", icon: Building2, group: "Account", layout: "padded", ready: true },
  { id: "identity", label: "Identity", path: "identity", icon: Users, group: "Account", layout: "padded", ready: true },
  { id: "data_planes", label: "Data planes", path: "data-planes", icon: Server, group: "Platform", layout: "padded", ready: true },
];

export function accountArea(id: AccountAreaId) {
  const area = ACCOUNT_AREAS.find((a) => a.id === id)!;
  const does = contract.consoles.find((c) => c.id === "account")?.areas.find((a) => a.id === id)?.does;
  return { ...area, does };
}
