"use client";

import { useCallback } from "react";
import { useOptionalWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogPath, objectPath, type ObjectKind } from "@/features/catalog/paths";

const OBJECT_KIND: Record<string, ObjectKind> = { volume: "volume", function: "function", registered_model: "model" };

/**
 * Link to a catalog, schema, table, volume, function or model in the catalog
 * explorer; null for metastore-level securables and outside the workspace
 * console (the account console has no explorer).
 */
export function useSecurableHref() {
  const route = useOptionalWorkspaceRoute();
  const root = route?.root ?? null;
  return useCallback(
    (type: string, fullName: string): string | null => {
      if (root === null) return null;
      const [catalog, schema, leaf] = fullName.split(".");
      if (type === "catalog" && catalog) return catalogPath(root, catalog);
      if (type === "schema" && catalog && schema) return catalogPath(root, catalog, schema);
      if (type === "table" && catalog && schema && leaf) return catalogPath(root, catalog, schema, leaf);
      const kind = OBJECT_KIND[type];
      if (kind && catalog && schema && leaf) return objectPath(root, catalog, schema, leaf, kind);
      return null;
    },
    [root],
  );
}
