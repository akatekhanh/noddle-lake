"use client";

import { Button, Card, DataTable, EmptyState } from "@/components/kit";
import type { Job, JobStatus } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { runColumns } from "./run-columns";

type Props = {
  rows: Job[] | undefined;
  /** When the rows were read; durations of active runs count up to it. */
  now: number;
  state: JobStatus | null;
  error: unknown;
  onRetry: () => void;
  onOpen: (job: Job) => void;
  onSubmit: () => void;
};

export function RunsTable({ rows, now, state, error, onRetry, onOpen, onSubmit }: Props) {
  const { principal } = useSession();
  return (
    <Card flush>
      <DataTable
        aria-label="Job runs"
        columns={runColumns(principal, now)}
        rows={rows}
        rowKey={(job) => job.id}
        error={error}
        onRetry={onRetry}
        onRowClick={onOpen}
        defaultSort={{ id: "created", desc: true }}
        empty={
          state ? (
            <EmptyState kind="no-matches" description={`No ${state} runs. Pick another state or All.`} />
          ) : (
            <EmptyState
              kind="no-data"
              title="No runs yet"
              description="Runs of this workspace you can view show up here: SQL jobs, mart copies and syncs."
              action={
                <Button size="sm" variant="primary" onClick={onSubmit}>
                  Submit SQL job
                </Button>
              }
            />
          )
        }
      />
    </Card>
  );
}
