"use client";

import { Play, RefreshCw } from "lucide-react";
import { useState } from "react";
import { Button, EmptyState } from "@/components/kit";
import { ResultTable, WidgetContent } from "@/features/dashboards/charts/widget-view";
import type { Answer } from "../events";
import { answerChart } from "../model";
import { useAnswerResult } from "../queries";
import { resultErrorCue } from "../run-sql";

// An answer's rows: the browser runs its SQL on the space's warehouse
// through the query gateway as the asker (data_paths.qa_space_answer) and
// shows the first rows as a table under a chart drawn with the dashboards'
// chart components. A live answer runs on its result event; a loaded one
// only when asked (results are never stored). Failures are cues.

export function AnswerResult({ answer }: { answer: Answer }) {
  const [requested, setRequested] = useState(false);
  const fetch = answer.fetch;
  const run = answer.autoRun || requested;
  const q = useAnswerResult({
    sql: answer.sql,
    parameters: answer.parameters,
    warehouseId: fetch?.warehouseId ?? null,
    maxRows: fetch?.maxRows ?? 1000,
    enabled: run && fetch !== null,
  });
  if (!fetch || !answer.sql) return null;
  if (!fetch.warehouseId) {
    return <EmptyState kind="no-data" compact title="No SQL warehouse" description="This space has no SQL warehouse to run answers on; a curator picks one." />;
  }
  if (!run) {
    return (
      <div className="flex items-center gap-2 text-xs text-muted">
        <Button size="sm" icon={Play} onClick={() => setRequested(true)}>
          Run SQL
        </Button>
        Results are not stored; run the SQL again to see them, with your current access.
      </div>
    );
  }
  if (q.isPending) return <div aria-label="Running the answer's SQL" className="h-24 animate-shimmer rounded-md bg-subtle" />;
  if (q.error || !q.data) {
    const cue = resultErrorCue(q.error);
    return (
      <EmptyState
        kind={cue.denied ? "no-permission" : "error"}
        compact
        title={cue.title}
        description={cue.detail}
        action={
          <Button size="sm" variant="ghost" icon={RefreshCw} onClick={() => void q.refetch()}>
            Run again
          </Button>
        }
      />
    );
  }
  const result = q.data;
  const shown = result.rows.length > fetch.maxRows ? { ...result, rows: result.rows.slice(0, fetch.maxRows), truncated: true } : result;
  const label = `Answer to ${answer.question}`;
  const chart = answerChart(shown, answer.chart, label);
  return (
    <div className="flex flex-col gap-2">
      {chart && chart.type !== "table" ? (
        <div className={chart.type === "kpi" ? "h-24" : "h-60"} data-testid="answer-chart">
          <WidgetContent widget={chart} result={shown} tableView={false} />
        </div>
      ) : null}
      <div className="max-h-80 overflow-auto rounded-md border border-border">
        <ResultTable result={shown} label={`Result of ${answer.question}`} />
      </div>
      <p className="text-2xs text-muted">
        {shown.truncated ? `Showing the first ${shown.rows.length.toLocaleString("en-US")} rows.` : `${shown.rows.length.toLocaleString("en-US")} ${shown.rows.length === 1 ? "row" : "rows"}.`}
      </p>
    </div>
  );
}
