import { Bot, Boxes, Briefcase, ClipboardCheck, Database, DatabaseZap, FlaskConical, LayoutDashboard, Library, MessageSquareText, MessagesSquare, Network, Plug, Search, Server, Settings2, Store, Table2 } from "lucide-react";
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
export type WorkspaceAreaId =
  | "catalog"
  | "jobs"
  | "sql"
  | "dashboards"
  | "marts"
  | "oltp"
  | "settings"
  | "models"
  | "serving"
  | "ai_gateway"
  | "vector_search"
  | "features"
  | "playground"
  | "qa"
  | "mcp"
  | "agents"
  | "evaluation"
  | "review";

export const WORKSPACE_AREAS: ConsoleArea<WorkspaceAreaId>[] = [
  { id: "catalog", label: "Catalog", path: "catalog", icon: Library, group: "Data", layout: "full-bleed", ready: true },
  { id: "sql", label: "SQL", path: "sql", icon: Database, group: "Data", layout: "full-bleed", ready: true },
  // Phase 15 (P15c): dashboards over SQL datasets, queries run as the viewer.
  { id: "dashboards", label: "Dashboards", path: "dashboards", icon: LayoutDashboard, group: "Analytics", layout: "padded", ready: true },
  { id: "jobs", label: "Jobs", path: "jobs", icon: Briefcase, group: "Workloads", layout: "padded", ready: true },
  // Serving: copies of lake data for apps and dashboards (marts are not catalog objects).
  { id: "marts", label: "Marts", path: "marts", icon: Store, group: "Serving", layout: "padded", ready: true },
  { id: "oltp", label: "Databases", path: "oltp", icon: DatabaseZap, group: "Serving", layout: "padded", ready: true },
  // Phase 10: the AI product's areas (business-spec ai).
  { id: "models", label: "Models", path: "models", icon: Boxes, group: "AI", layout: "padded", ready: true },
  { id: "serving", label: "Model serving", path: "serving", icon: Server, group: "AI", layout: "padded", ready: true },
  { id: "ai_gateway", label: "AI gateway", path: "ai-gateway", icon: Network, group: "AI", layout: "padded", ready: true },
  { id: "vector_search", label: "Vector search", path: "vector-search", icon: Search, group: "AI", layout: "padded", ready: true },
  { id: "features", label: "Feature tables", path: "features", icon: Table2, group: "AI", layout: "padded", ready: true },
  { id: "playground", label: "Playground", path: "playground", icon: MessageSquareText, group: "AI", layout: "padded", ready: true },
  // Phase 16 (P16a): Q&A spaces - questions over curated data, answers run as the asker.
  { id: "qa", label: "Q&A spaces", path: "qa", icon: MessagesSquare, group: "AI", layout: "padded", ready: true },
  // Phase 16 (P16b): managed MCP servers - URLs, client configuration, tools preview.
  { id: "mcp", label: "MCP servers", path: "mcp", icon: Plug, group: "AI", layout: "padded", ready: true },
  // Phase 17 (P17a): agents served as endpoints, their evaluation and expert review.
  { id: "agents", label: "Agents", path: "agents", icon: Bot, group: "AI", layout: "padded", ready: true },
  { id: "evaluation", label: "Evaluation", path: "evaluation", icon: FlaskConical, group: "AI", layout: "padded", ready: true },
  { id: "review", label: "Review app", path: "review", icon: ClipboardCheck, group: "AI", layout: "padded", ready: true },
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
