"use client";

import { useHolds } from "@/features/permissions/queries";
import type { CatalogInfo } from "@/lib/api/types";
import { BindingsCard } from "./bindings-card";
import { IsolationCard } from "./isolation-card";

/** Isolation mode and workspace bindings of a catalog (business-spec workspace_binding). */
/** `readOnly` (the system catalog) hides the isolation and binding controls even from MANAGE holders. */
export function WorkspacesPanel({ catalog, readOnly = false }: { catalog: CatalogInfo; readOnly?: boolean }) {
  const holdsManage = useHolds("catalog", catalog.name, "MANAGE");
  const canManage = holdsManage && !readOnly;
  return (
    <div className="flex flex-col gap-4">
      <IsolationCard catalog={catalog} canManage={canManage} />
      <BindingsCard catalog={catalog} canManage={canManage} />
    </div>
  );
}
