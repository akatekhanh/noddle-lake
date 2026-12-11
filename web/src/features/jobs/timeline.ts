import { contract } from "@/generated/contract";
import type { Job, JobStatus } from "@/lib/api/types";

// The run's path through business-spec state_machine: pending, then
// running (claimed by an agent), then one terminal state. A run cancelled
// before any agent claimed it skips running.
export type StepStatus = "done" | "current" | "upcoming";
export type TimelineStep = {
  /** A job state, or "end" for the not-yet-known terminal state. */
  state: JobStatus | "end";
  at: number | null;
  /** The transition that led here (action and role from the contract). */
  via: string | null;
  note: string | null;
  status: StepStatus;
};

const TERMINAL = contract.stateMachine.terminal as readonly string[];

function via(from: string, to: string): string | null {
  const transition = contract.stateMachine.transitions.find((t) => t.from === from && t.to === to);
  return transition ? `${transition.action.replaceAll("_", " ")} by ${transition.role.replaceAll("_", " ")}` : null;
}

export function isTerminal(status: JobStatus): boolean {
  return TERMINAL.includes(status);
}

export function jobTimeline(job: Job): TimelineStep[] {
  const attempts = `Attempt ${job.attempt} of ${job.max_attempts}`;
  const pending: TimelineStep = {
    state: "pending",
    at: job.created_at,
    via: null,
    note: "Recorded; waiting for a data-plane agent.",
    status: job.status === "pending" ? "current" : "done",
  };
  const running = (status: StepStatus): TimelineStep => ({
    state: "running",
    at: null,
    via: via("pending", "running"),
    note: status === "upcoming" ? null : `${attempts}${job.claimed_by ? ` on ${job.claimed_by}` : ""}.`,
    status,
  });
  const end: TimelineStep = { state: "end", at: null, via: null, note: "Succeeded, failed or cancelled.", status: "upcoming" };

  switch (job.status) {
    case "pending":
      return [pending, running("upcoming"), end];
    case "running":
      return [pending, running("current"), end];
    case "cancelled": {
      const ran = job.attempt > 0 || Boolean(job.claimed_by);
      const from = ran ? "running" : "pending";
      const cancelled: TimelineStep = { state: "cancelled", at: job.finished_at ?? null, via: via(from, "cancelled"), note: null, status: "current" };
      return ran ? [pending, running("done"), cancelled] : [pending, cancelled];
    }
    default: {
      const note = job.status === "failed" ? `Final after ${attempts.toLowerCase()}.` : null;
      return [pending, running("done"), { state: job.status, at: job.finished_at ?? null, via: via("running", job.status), note, status: "current" }];
    }
  }
}
