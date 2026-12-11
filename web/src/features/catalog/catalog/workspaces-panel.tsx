"use client";

import { useHolds } from "@/features/permissions/queries";
import type { CatalogInfo } from "@/lib/api/types";
import { BindingsCard } from "./bindings-card";
import { IsolationCard } from "./isolation-card";

/** Isolation mode and workspace bindings of a catalog (business-spec workspace_binding). */
export function WorkspacesPanel({ catalog }: { catalog: CatalogInfo }) {
  const canManage = useHolds("catalog", catalog.name, "MANAGE");
  return (
    <div className="flex flex-col gap-4">
      <IsolationCard catalog={catalog} canManage={canManage} />
      <BindingsCard catalog={catalog} canManage={canManage} />
    </div>
  );
}
