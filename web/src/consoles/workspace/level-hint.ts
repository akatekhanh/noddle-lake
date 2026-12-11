import type { WorkspaceLevel } from "@/lib/api/types";

/** Switcher note for the caller's level in a workspace (members get none). */
export function levelHint(level: WorkspaceLevel): string | undefined {
  return level === "WORKSPACE_ADMIN" ? "admin" : undefined;
}
