"use client";

import { useCallback } from "react";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { catalogPath, objectPath, type ObjectKind } from "./paths";

/** Builds catalog links inside the current workspace console. */
export function useCatalogHref() {
  const { root } = useWorkspaceRoute();
  return useCallback((catalog?: string, schema?: string, table?: string) => catalogPath(root, catalog, schema, table), [root]);
}

/** Builds links to volumes, functions and models inside the current workspace console. */
export function useObjectHref() {
  const { root } = useWorkspaceRoute();
  return useCallback(
    (catalog: string, schema: string, name: string, kind: ObjectKind) => objectPath(root, catalog, schema, name, kind),
    [root],
  );
}
