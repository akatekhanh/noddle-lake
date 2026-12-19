"use client";

import { Briefcase, ChevronLeft, ChevronRight, Plus } from "lucide-react";
import { useState } from "react";
import { Button, PageBody, PageHeader, Toolbar } from "@/components/kit";
import { FilterChips, RunStrip, useListShortcuts } from "@/components/patterns";
import { countBy, includesText } from "@/lib/format";
import type { Job, JobKind, JobStatus } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { JOB_STATES, kindLabel, runSummary } from "./job-format";
import { RunTiles } from "./list/run-tiles";
import { RunsTable } from "./list/runs-table";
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
 * newest first). State tiles apply the server-side state filter (?state=),
 * paging is the API's page token (?cursor=); kind (?kind=), "run as me"
 * (?mine=1) and the text filter (?q=) narrow the loaded page. Submit with
 * `n`, focus the filter with `/`, run detail in a slide-over (?run=).
 */
export function JobsPage() {
  const { get, patch } = useUrlState();
  const { principal } = useSession();
  const [submitting, setSubmitting] = useState(false);
  useListShortcuts({ onNew: () => setSubmitting(true) });
  const state = parseState(get("state"));
  const cursor = get("cursor");
  const runs = useRuns(state, cursor);
  const filter = get("q") ?? "";
  const kind = get("kind") as JobKind | null;
  const mine = get("mine") === "1";
  const next = runs.data?.next;
  const loaded = runs.data?.jobs;
  const kinds = loaded ? countBy(loaded, (job) => job.kind) : {};
  const rows = loaded?.filter((job) => matches(job, filter) && (!kind || job.kind === kind) && (!mine || job.run_as === principal));
  const filtered = Boolean(state || filter || kind || mine);
  const clear = () => patch({ state: null, q: null, kind: null, mine: null, cursor: null, page: null });

  return (
    <PageBody>
      <PageHeader
        title="Jobs"
        icon={Briefcase}
        description="Work that runs in the data plane: SQL jobs, mart copies and syncs. A job runs as its run-as principal."
        facts={
          loaded && !state && !cursor ? (
            <span className="inline-flex items-center gap-2">
              <span>Latest runs</span>
              <RunStrip runs={loaded.map((job) => ({ id: job.id, status: job.status, at: job.created_at }))} slots={20} />
            </span>
          ) : null
        }
        actions={
          <Button variant="primary" icon={Plus} onClick={() => setSubmitting(true)} aria-keyshortcuts="n">
            Submit SQL job
          </Button>
        }
      />
      <RunTiles value={state} onChange={(nextState) => patch({ state: nextState, cursor: null, page: null })} />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value, page: null }), placeholder: "Filter this page by id, kind, run as or SQL" }}>
        <FilterChips<"1">
          aria-label="Run as"
          value={mine ? "1" : null}
          onChange={(value) => patch({ mine: value, page: null })}
          options={[{ value: "1", label: "Run as me" }]}
        />
        {Object.keys(kinds).length > 1 || kind ? (
          <FilterChips<JobKind>
            aria-label="Kind"
            value={kind}
            onChange={(value) => patch({ kind: value, page: null })}
            options={(Object.entries(kinds) as [JobKind, number][]).map(([value, count]) => ({ value, label: kindLabel(value), count }))}
          />
        ) : null}
      </Toolbar>
      <RunsTable
        rows={rows}
        now={runs.dataUpdatedAt}
        filtered={filtered}
        error={runs.error}
        onRetry={() => void runs.refetch()}
        onOpen={(job) => patch({ run: job.id, runtab: null }, "push")}
        onSubmit={() => setSubmitting(true)}
        onClear={clear}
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
