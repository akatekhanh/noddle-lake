"use client";

import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Workflow, WorkflowSummary } from "@/lib/api/endpoints/workflows";
import { useSession } from "@/lib/session/session-context";
import { abilities, callerLevel } from "./model";

/** The caller's level on `workflow` and what it allows in the UI (model.abilities). */
export function useWorkflowAbilities(workflow: Pick<Workflow | WorkflowSummary, "owner" | "caller_level"> | undefined) {
  const { principal } = useSession();
  const { workspace } = useWorkspaceRoute();
  const level = workflow ? callerLevel(workflow, principal, workspace.level) : null;
  return { level, ...abilities(level) };
}
