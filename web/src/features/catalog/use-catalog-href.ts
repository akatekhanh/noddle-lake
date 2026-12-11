"use client";

import { useCallback } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogPath } from "./paths";

/** Builds catalog links inside the current workspace console. */
export function useCatalogHref() {
  const { root } = useWorkspaceRoute();
  return useCallback((catalog?: string, schema?: string, table?: string) => catalogPath(root, catalog, schema, table), [root]);
}
