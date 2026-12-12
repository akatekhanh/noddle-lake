import { Boxes, Cpu, Gauge, Layers, Workflow, type LucideIcon } from "lucide-react";
import type { ConsoleArea } from "@/components/kit";
import { contract } from "@/generated/contract";
import type { ProductId } from "@/lib/api/types";
import { WORKSPACE_AREAS } from "./areas";

// Product switcher of the workspace console (business-spec products,
// architecture.yaml web_app.consoles[workspace].products). Each product
// shows the contract's list of areas; an area in every list (catalog,
// compute, settings) is shared. Areas with no backend yet are PLANNED_AREAS:
// a real route with an empty state saying what will be there (guarded by
// products.test.ts against the contract lists).

export const PRODUCTS: ProductId[] = ["lakehouse", "ai"];

export const PRODUCT_LABEL: Record<ProductId, string> = { lakehouse: "Lakehouse", ai: "AI" };

export const PRODUCT_ICON: Record<ProductId, LucideIcon> = { lakehouse: Layers, ai: Boxes };

/** An area with no backend yet: what it will hold, and when it arrives. */
export type PlannedArea = ConsoleArea & { holds: string; arrives: string };

const LATER = "a later phase of the lakehouse platform";

export const PLANNED_AREAS: PlannedArea[] = [
  { id: "compute", label: "Compute", path: "compute", icon: Cpu, group: "Workloads", layout: "padded", ready: true, arrives: LATER, holds: "The compute that runs this workspace's jobs, queries and endpoints, with its size and limits. It is shared by every product." },
  { id: "workflows", label: "Workflows", path: "workflows", icon: Workflow, group: "Workloads", layout: "padded", ready: true, arrives: LATER, holds: "Multi-task workflows that chain jobs, with schedules, triggers and run history." },
  { id: "insights", label: "Query insights", path: "insights", icon: Gauge, group: "Workloads", layout: "padded", ready: true, arrives: LATER, holds: "This workspace's query history, with duration, rows read and the slowest statements." },
];

const ALL_AREAS: ConsoleArea[] = [...WORKSPACE_AREAS, ...PLANNED_AREAS];

/** Area ids per product, from the contract. */
export function productAreaIds(product: ProductId): string[] {
  const workspace = contract.consoles.find((c) => c.id === "workspace");
  const lists = (workspace?.products ?? {}) as Record<string, readonly string[]>;
  return [...(lists[product] ?? [])];
}

/** The navigation of one product, in the contract's order. */
export function productAreas(product: ProductId): ConsoleArea[] {
  return productAreaIds(product).flatMap((id) => ALL_AREAS.filter((area) => area.id === id));
}

export function plannedArea(id: string): PlannedArea | undefined {
  return PLANNED_AREAS.find((area) => area.id === id);
}

/**
 * Products enabled for the workspace. A server that does not send the list
 * (or sends none we know) gets both, like createAccount's default, so the
 * switcher shows; the server still refuses what the account lacks.
 */
export function enabledProducts(products: readonly ProductId[] | null | undefined): ProductId[] {
  const enabled = PRODUCTS.filter((p) => products?.includes(p));
  return enabled.length > 0 ? enabled : [...PRODUCTS];
}

/** The area a workspace-console path opens (`/w/<ws>/<area path>/...`), or null for the workspace root. */
export function areaOfPath(pathname: string): ConsoleArea | null {
  const segment = /^\/w\/[^/]+\/([^/?#]+)/.exec(pathname)?.[1];
  return segment ? (ALL_AREAS.find((area) => area.path === segment) ?? null) : null;
}

/** The products whose navigation holds the area of this path (empty: none, or the workspace root). */
export function productsOfPath(pathname: string): ProductId[] {
  const area = areaOfPath(pathname);
  return area ? PRODUCTS.filter((p) => productAreaIds(p).includes(area.id)) : [];
}
