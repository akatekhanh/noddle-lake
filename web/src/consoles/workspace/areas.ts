import { Briefcase, Database, DatabaseZap, Library, Settings2 } from "lucide-react";
import type { ConsoleArea } from "@/components/kit";
import { contract } from "@/generated/contract";

// Workspace console registry: one entry per architecture.yaml
// web_app.consoles[workspace].areas item (guarded by areas.test.ts).
// To build an area:
//   1. set `ready: true` here;
//   2. replace src/app/w/[workspace]/<path>/page.tsx (now a placeholder)
//      with the real page: kit components only, <PageBody> for padded
//      areas or an own full-bleed layout (see catalog/layout.tsx);
//   3. put its code in src/features/<id>/ (queries.ts for keys and hooks)
//      and its calls in src/lib/api/endpoints/<id>.ts. Requests made under
//      /w/<workspace>/ carry that workspace automatically.
export type WorkspaceAreaId = "catalog" | "jobs" | "sql" | "oltp" | "settings";

export const WORKSPACE_AREAS: ConsoleArea<WorkspaceAreaId>[] = [
  { id: "catalog", label: "Catalog", path: "catalog", icon: Library, group: "Data", layout: "full-bleed", ready: true },
  { id: "sql", label: "SQL", path: "sql", icon: Database, group: "Data", layout: "full-bleed", ready: true },
  { id: "jobs", label: "Jobs", path: "jobs", icon: Briefcase, group: "Workloads", layout: "padded", ready: true },
  { id: "oltp", label: "Databases", path: "oltp", icon: DatabaseZap, group: "Workloads", layout: "padded", ready: true },
  { id: "settings", label: "Settings", path: "settings", icon: Settings2, group: "Workspace", layout: "padded", ready: true },
];

export function workspaceRoot(workspace: string): string {
  return `/w/${encodeURIComponent(workspace)}`;
}

export function workspaceArea(id: WorkspaceAreaId) {
  const area = WORKSPACE_AREAS.find((a) => a.id === id)!;
  const does = contract.consoles.find((c) => c.id === "workspace")?.areas.find((a) => a.id === id)?.does;
  return { ...area, does };
}
