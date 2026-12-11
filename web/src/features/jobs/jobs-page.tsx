"use client";

import { Briefcase, ChevronLeft, ChevronRight, Plus } from "lucide-react";
import { useState } from "react";
import { Button, PageBody, PageHeader, Toolbar } from "@/components/kit";
import { includesText } from "@/lib/format";
import type { Job, JobStatus } from "@/lib/api/types";
import { useUrlState } from "@/lib/url-state";
import { JOB_STATES, kindLabel, runSummary } from "./job-format";
import { RunsTable } from "./list/runs-table";
import { StateFilter } from "./list/state-filter";
import { useRuns } from "./queries";
import { RunSlideOver } from "./run/run-slide-over";
import { SubmitJobDialog } from "./submit-job-dialog";

function parseState(raw: string | null): JobStatus | null {
  return JOB_STATES.find((state) => state === raw) ?? null;
}

function matches(job: Job, filter: string): boolean {
  return (
    filter === "" ||
    includesText(job.id, filter) ||
    includesText(kindLabel(job.kind), filter) ||
    includesText(job.run_as ?? "", filter) ||
    includesText(runSummary(job) ?? "", filter)
  );
}

/**
 * /w/<workspace>/jobs: the runs of the workspace the caller may view (listJobs,
 * newest first), with the state filter (?state=) and paging (?cursor= holds
 * the page token) done by the API, submit, and run detail in a slide-over
 * (?run=).
 */
export function JobsPage() {
  const { get, patch } = useUrlState();
  const [submitting, setSubmitting] = useState(false);
  const state = parseState(get("state"));
  const cursor = get("cursor");
  const runs = useRuns(state, cursor);
  const filter = get("q") ?? "";
  const next = runs.data?.next;
  const rows = runs.data?.jobs.filter((job) => matches(job, filter));

  return (
    <PageBody>
      <PageHeader
        title="Jobs"
        icon={Briefcase}
        description="Work that runs in the data plane: SQL jobs, mart copies and syncs. A job runs as its run-as principal."
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setSubmitting(true)}>
            Submit SQL job
          </Button>
        }
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter this page by id, kind, run as or SQL" }}>
        <StateFilter value={state} counts={null} onChange={(nextState) => patch({ state: nextState, cursor: null, page: null })} />
      </Toolbar>
      <RunsTable
        rows={rows}
        now={runs.dataUpdatedAt}
        state={state}
        error={runs.error}
        onRetry={() => void runs.refetch()}
        onOpen={(job) => patch({ run: job.id, runtab: null }, "push")}
        onSubmit={() => setSubmitting(true)}
      />
      {cursor || next ? (
        <nav aria-label="Run pages" className="mt-2 flex items-center justify-end gap-2">
          <Button size="sm" icon={ChevronLeft} disabled={!cursor} onClick={() => patch({ cursor: null, page: null }, "push")}>
            Newest
          </Button>
          <Button size="sm" icon={ChevronRight} disabled={!next} onClick={() => patch({ cursor: next ?? null, page: null }, "push")}>
            Older
          </Button>
        </nav>
      ) : null}
      <p className="mt-2 text-xs text-muted">
        Runs you can view in this workspace, newest first; workspace admins see every run. Active runs refresh every 2 seconds while this tab is
        visible.
      </p>
      <SubmitJobDialog open={submitting} onOpenChange={setSubmitting} />
      <RunSlideOver id={get("run")} onClose={() => patch({ run: null, runtab: null })} />
    </PageBody>
  );
}
