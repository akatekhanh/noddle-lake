import type { WorkflowSummary } from "@/lib/api/endpoints/workflows";
import { isRunActive } from "../model";

// Client-side views of the workflows list (?view=), shown as KPI tiles.
export const WORKFLOW_VIEWS = ["failing", "active", "scheduled", "paused", "never"] as const;
export type WorkflowView = (typeof WORKFLOW_VIEWS)[number];

export const VIEW_LABEL: Record<WorkflowView, string> = {
  failing: "Last run failed",
  active: "Running now",
  scheduled: "Scheduled",
  paused: "Paused",
  never: "Never run",
};

export function inView(workflow: WorkflowSummary, view: WorkflowView): boolean {
  switch (view) {
    case "failing":
      return workflow.last_run?.state === "failed";
    case "active":
      return isRunActive(workflow.last_run);
    case "scheduled":
      return workflow.trigger_kind !== "manual" && !workflow.paused;
    case "paused":
      return workflow.paused && workflow.trigger_kind !== "manual";
    case "never":
      return !workflow.last_run;
  }
}

export function parseView(raw: string | null): WorkflowView | null {
  return WORKFLOW_VIEWS.find((view) => view === raw) ?? null;
}
