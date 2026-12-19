"use client";

import { FilterTiles, type FilterTile } from "@/components/patterns";
import { countBy } from "@/lib/format";
import type { JobStatus } from "@/lib/api/types";
import { RUNS_PAGE_SIZE, useRuns } from "../queries";

/**
 * State tiles over the newest page of runs (listJobs has no per-state
 * totals, so the counts say "of the latest N"). Clicking a tile applies
 * the server-side state filter (?state=).
 */
export function RunTiles({ value, onChange }: { value: JobStatus | null; onChange: (state: JobStatus | null) => void }) {
  const latest = useRuns(null, null);
  const jobs = latest.data?.jobs;
  const counts = jobs ? countBy(jobs, (job) => job.status) : undefined;
  const of = jobs ? `of the latest ${jobs.length}` : undefined;
  const tile = (state: JobStatus, label: string, alert = false): FilterTile<JobStatus> => ({
    value: state,
    label,
    count: counts ? (counts[state] ?? 0) : undefined,
    hint: of,
    alert,
  });
  return (
    <FilterTiles<JobStatus>
      aria-label="Runs by state"
      value={value}
      onChange={onChange}
      tiles={[
        { value: null, label: "All runs", count: jobs ? jobs.length : undefined, hint: jobs && jobs.length >= RUNS_PAGE_SIZE ? "newest page" : "loaded" },
        tile("running", "Running"),
        tile("pending", "Pending"),
        tile("failed", "Failed", true),
        tile("succeeded", "Succeeded"),
        tile("cancelled", "Cancelled"),
      ]}
    />
  );
}
