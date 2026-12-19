"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { contract } from "@/generated/contract";
import {
  cancelStatement,
  executeStatement,
  getStatement,
  isFinished,
  type ExecuteStatement,
  type Statement,
} from "@/lib/api/endpoints/warehouse";
import { ApiError } from "@/lib/api/errors";
import { runServingQuery, type QueryResult } from "@/lib/gateway/run-query";

// Runs of the SQL editor, one per query tab, in memory only. A warehouse
// statement is submitted with a short wait, then polled (getStatement) with
// a growing interval until it finishes; Cancel calls cancelStatement. A mart
// query (serving engine) is one synchronous gateway call. A newer run of the
// same tab abandons the older one's polling.

export type RunPhase = "running" | "succeeded" | "failed" | "cancelled";

export type TabRun = {
  kind: "warehouse" | "marts";
  sql: string;
  /** The default catalog and schema the statement ran with (names short names in it). */
  context?: { catalog: string; schema: string };
  phase: RunPhase;
  startedAt: number;
  /** Latest statement seen (warehouse runs). */
  statement?: Statement;
  result?: QueryResult;
  error?: unknown;
  /** Wall time in the browser, set when the run ends. */
  elapsedMs?: number;
  /** Engine-reported duration and bytes read (warehouse runs). */
  durationMs?: number | null;
  bytesRead?: number | null;
  cancelling?: boolean;
};

/** Seconds executeStatement waits before answering "running". */
export const SUBMIT_WAIT_SECONDS = 2;
/** Poll delays: quick at first, then once a second. */
export const POLL_DELAYS_MS = [250, 500, 1000];
export const ROW_LIMIT = 1000;

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** A failed statement's error as an ApiError with the contract's HTTP status for its code. */
export function statementError(statement: Statement): ApiError {
  const code = statement.error?.error_code ?? "INTERNAL_ERROR";
  const http = contract.errors.find((e) => e.code === code)?.http ?? 500;
  return new ApiError(http, { error_code: code, message: statement.error?.message ?? code, details: statement.error?.details });
}

function outcome(statement: Statement, startedAt: number): Partial<TabRun> {
  const base = { statement, cancelling: false, elapsedMs: Date.now() - startedAt };
  if (statement.status === "succeeded") {
    const result: QueryResult = {
      columns: statement.columns ?? [],
      rows: statement.rows ?? [],
      row_count: statement.row_count ?? statement.rows?.length ?? 0,
      truncated: statement.truncated ?? false,
    };
    return { ...base, phase: "succeeded", result, durationMs: statement.duration_ms, bytesRead: statement.bytes_read };
  }
  if (statement.status === "failed") return { ...base, phase: "failed", error: statementError(statement) };
  return { ...base, phase: "cancelled", durationMs: statement.duration_ms };
}

type WarehouseRequest = Omit<ExecuteStatement, "wait_seconds" | "row_limit">;

export function useStatementRuns(workspace: string, onSubmitted?: () => void) {
  const [runs, setRuns] = useState<Record<string, TabRun>>({});
  const generations = useRef(new Map<string, number>());
  const statementIds = useRef(new Map<string, string>());
  const cancelAsked = useRef(new Set<string>());
  const disposed = useRef(false);

  useEffect(() => {
    disposed.current = false;
    return () => {
      disposed.current = true;
    };
  }, []);

  const patch = useCallback((tab: string, next: Partial<TabRun>) => {
    setRuns((all) => (all[tab] ? { ...all, [tab]: { ...all[tab], ...next } } : all));
  }, []);

  /** Starts a new run of `tab`; the returned check is false once a newer run (or unmount) took over. */
  const begin = useCallback((tab: string, run: TabRun) => {
    const generation = (generations.current.get(tab) ?? 0) + 1;
    generations.current.set(tab, generation);
    statementIds.current.delete(tab);
    cancelAsked.current.delete(tab);
    setRuns((all) => ({ ...all, [tab]: run }));
    return () => !disposed.current && generations.current.get(tab) === generation;
  }, []);

  const runMarts = useCallback(
    async (tab: string, sql: string) => {
      const startedAt = Date.now();
      const live = begin(tab, { kind: "marts", sql, phase: "running", startedAt });
      try {
        const result = await runServingQuery(workspace, sql);
        if (live()) patch(tab, { phase: "succeeded", result, elapsedMs: Date.now() - startedAt });
      } catch (error) {
        if (live()) patch(tab, { phase: "failed", error });
      }
    },
    [begin, patch, workspace],
  );

  const runWarehouse = useCallback(
    async (tab: string, request: WarehouseRequest) => {
      const startedAt = Date.now();
      const context = { catalog: request.catalog ?? "", schema: request.schema ?? "" };
      const live = begin(tab, { kind: "warehouse", sql: request.statement, context, phase: "running", startedAt });
      try {
        let statement = await executeStatement(workspace, { ...request, row_limit: ROW_LIMIT, wait_seconds: SUBMIT_WAIT_SECONDS });
        if (!live()) return;
        onSubmitted?.();
        statementIds.current.set(tab, statement.statement_id);
        patch(tab, { statement });
        if (cancelAsked.current.has(tab) && !isFinished(statement.status)) {
          statement = await cancelStatement(workspace, statement.statement_id);
        }
        for (let attempt = 0; !isFinished(statement.status); attempt += 1) {
          await sleep(POLL_DELAYS_MS[Math.min(attempt, POLL_DELAYS_MS.length - 1)]!);
          if (!live()) return;
          statement = await getStatement(workspace, statement.statement_id);
          if (!live()) return;
          if (!isFinished(statement.status)) patch(tab, { statement });
        }
        if (live()) patch(tab, outcome(statement, startedAt));
      } catch (error) {
        if (live()) patch(tab, { phase: "failed", error, cancelling: false });
      }
    },
    [begin, onSubmitted, patch, workspace],
  );

  const cancel = useCallback(
    async (tab: string) => {
      const id = statementIds.current.get(tab);
      patch(tab, { cancelling: true });
      if (!id) {
        // Still submitting: cancel as soon as the statement id is known.
        cancelAsked.current.add(tab);
        return;
      }
      const generation = generations.current.get(tab);
      try {
        const statement = await cancelStatement(workspace, id);
        if (generations.current.get(tab) !== generation || !isFinished(statement.status)) return;
        // Stop the poll loop and show the final state now.
        generations.current.set(tab, (generation ?? 0) + 1);
        patch(tab, outcome(statement, Date.now()));
        setRuns((all) => {
          const run = all[tab];
          return run ? { ...all, [tab]: { ...run, elapsedMs: Date.now() - run.startedAt } } : all;
        });
      } catch (error) {
        patch(tab, { cancelling: false, error });
      }
    },
    [patch, workspace],
  );

  const forget = useCallback((tab: string) => {
    generations.current.set(tab, (generations.current.get(tab) ?? 0) + 1);
    setRuns((all) => {
      const { [tab]: _dropped, ...rest } = all;
      void _dropped;
      return rest;
    });
  }, []);

  return { runs, runMarts, runWarehouse, cancel, forget };
}
