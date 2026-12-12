"use client";

import { createContext, useContext, type ReactNode } from "react";
import type { WorkspaceLevel } from "@/lib/api/types";
import { workspaceRoot } from "./areas";

// The workspace of the current /w/<workspace>/ route. Areas build links
// with `root` and never hard-code /w/...
/** The route's workspace; `level` is the caller's level in it (getCurrentPrincipal). */
export type WorkspaceRef = { id: string; name: string; level?: WorkspaceLevel };
export type WorkspaceRoute = { workspace: WorkspaceRef; root: string };

const WorkspaceContext = createContext<WorkspaceRoute | null>(null);

export function WorkspaceRouteProvider({ workspace, children }: { workspace: WorkspaceRef; children: ReactNode }) {
  return <WorkspaceContext.Provider value={{ workspace, root: workspaceRoot(workspace.name) }}>{children}</WorkspaceContext.Provider>;
}

export function useWorkspaceRoute(): WorkspaceRoute {
  const route = useContext(WorkspaceContext);
  if (!route) throw new Error("useWorkspaceRoute must be used inside the workspace console");
  return route;
}

/** The route's workspace, or null outside the workspace console (shared components used by both consoles). */
export function useOptionalWorkspaceRoute(): WorkspaceRoute | null {
  return useContext(WorkspaceContext);
}
