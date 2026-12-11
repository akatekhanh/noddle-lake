import type { Job } from "@/lib/api/types";
import { jobTimeline } from "./timeline";

const base: Job = {
  id: "j1",
  workspace_id: "w",
  kind: "sql",
  status: "pending",
  owner: "ann",
  run_as: "ann",
  attempt: 0,
  max_attempts: 3,
  claimed_by: null,
  lease_expires_at: null,
  error: null,
  result: null,
  created_at: 1,
  finished_at: null,
  payload: {},
  caller_level: "IS_OWNER",
};

const states = (job: Partial<Job>) => jobTimeline({ ...base, ...job }).map((s) => `${s.state}:${s.status}`);

describe("jobTimeline (business-spec state_machine)", () => {
  it("walks pending -> running -> terminal", () => {
    expect(states({})).toEqual(["pending:current", "running:upcoming", "end:upcoming"]);
    expect(states({ status: "running", attempt: 1, claimed_by: "agent-1" })).toEqual(["pending:done", "running:current", "end:upcoming"]);
    expect(states({ status: "succeeded", attempt: 1, finished_at: 9 })).toEqual(["pending:done", "running:done", "succeeded:current"]);
  });

  it("names the contract transition and the attempt", () => {
    const steps = jobTimeline({ ...base, status: "failed", attempt: 3, finished_at: 9, error: "boom" });
    expect(steps[1]!.via).toBe("claim job by data plane agent");
    expect(steps[2]!.via).toBe("fail job by data plane agent");
    expect(steps[2]!.note).toBe("Final after attempt 3 of 3.");
  });

  it("skips running when a run is cancelled before any agent claimed it", () => {
    expect(states({ status: "cancelled", finished_at: 2 })).toEqual(["pending:done", "cancelled:current"]);
    expect(states({ status: "cancelled", attempt: 1, finished_at: 2 })).toEqual(["pending:done", "running:done", "cancelled:current"]);
  });
});
