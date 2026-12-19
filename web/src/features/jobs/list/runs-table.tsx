"use client";

import { Button, Card, DataTable } from "@/components/kit";
import { ListEmpty } from "@/components/patterns";
import type { Job } from "@/lib/api/types";
import { runActions, runColumns } from "./run-columns";

type Props = {
  rows: Job[] | undefined;
  /** When the rows were read; durations of active runs count up to it. */
  now: number;
  /** A state, kind, owner or text filter is active. */
  filtered: boolean;
  error: unknown;
  onRetry: () => void;
  onOpen: (job: Job) => void;
  onSubmit: () => void;
  onClear: () => void;
};

export function RunsTable({ rows, now, filtered, error, onRetry, onOpen, onSubmit, onClear }: Props) {
  return (
    <Card flush>
      <DataTable
        aria-label="Job runs"
        columns={runColumns(now)}
        rows={rows}
        rowKey={(job) => job.id}
        error={error}
        onRetry={onRetry}
        onRowClick={onOpen}
        rowActions={runActions}
        density="compact"
        defaultSort={{ id: "created", desc: true }}
        empty={
          <ListEmpty
            filtered={filtered}
            noun="runs"
            onClear={onClear}
            description="Runs of this workspace you can view show up here: SQL jobs, mart copies and syncs."
            action={
              <Button size="sm" variant="primary" onClick={onSubmit}>
                Submit SQL job
              </Button>
            }
          />
        }
      />
    </Card>
  );
}
