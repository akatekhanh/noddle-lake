"use client";

import { Copy, Download, FileJson, FileSpreadsheet, Info } from "lucide-react";
import { Chip, useToast } from "@/components/kit";
import { MenuButton } from "@/components/kit/menu-button";
import { formatBytes } from "@/features/insights/format";
import { formatCount, formatDuration } from "@/lib/format";
import type { QueryResult } from "@/lib/gateway/run-query";
import { toCsv, toJson, toTsv } from "./cells";
import { downloadText, exportFileName } from "./download";

type Props = {
  result: QueryResult;
  /** Engine-reported or browser-measured duration. */
  durationMs: number | null | undefined;
  bytesRead: number | null | undefined;
};

/**
 * The line above the grid: rows, duration and bytes read (one status line),
 * the column count and truncation as chips, and the Copy and Download menus.
 * Exports cover the rows in the browser only.
 */
export function ResultSummary({ result, durationMs, bytesRead }: Props) {
  const { toast } = useToast();
  const empty = result.rows.length === 0;
  const rows = formatCount(result.rows.length);

  const copy = async (format: "CSV" | "TSV") => {
    try {
      const text = format === "CSV" ? toCsv(result.columns, result.rows) : toTsv(result.columns, result.rows);
      await navigator.clipboard.writeText(text);
      toast({ title: `Copied ${rows} rows as ${format}.` });
    } catch {
      toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" });
    }
  };
  const download = (format: "csv" | "json") => {
    const text = format === "csv" ? toCsv(result.columns, result.rows) : toJson(result.columns, result.rows);
    downloadText(exportFileName(format), format === "csv" ? "text/csv;charset=utf-8" : "application/json", text);
    toast({ title: `Downloaded ${rows} rows as ${format.toUpperCase()}.` });
  };

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted">
        <div className="flex flex-wrap items-center gap-2">
          <span className="tabular-nums" role="status">
            {formatCount(result.row_count)} {result.row_count === 1 ? "row" : "rows"} in {formatDuration(durationMs)}
            {bytesRead !== null && bytesRead !== undefined ? `, ${formatBytes(bytesRead)} read` : ""}
          </span>
          <Chip tone="outline">
            {formatCount(result.columns.length)} {result.columns.length === 1 ? "column" : "columns"}
          </Chip>
          {result.truncated ? <Chip>truncated</Chip> : null}
        </div>
        <div className="flex gap-2">
          <MenuButton
            label="Copy"
            icon={Copy}
            disabled={empty}
            items={[
              { label: "Copy as CSV", icon: FileSpreadsheet, onSelect: () => void copy("CSV") },
              { label: "Copy as TSV", icon: FileSpreadsheet, onSelect: () => void copy("TSV") },
            ]}
          />
          <MenuButton
            label="Download"
            icon={Download}
            disabled={empty}
            items={[
              { label: "Download CSV", icon: FileSpreadsheet, onSelect: () => download("csv") },
              { label: "Download JSON", icon: FileJson, onSelect: () => download("json") },
            ]}
          />
        </div>
      </div>
      {result.truncated ? (
        <p role="note" className="flex items-start gap-1.5 rounded-md border border-border bg-subtle px-3 py-1.5 text-xs text-ink">
          <Info aria-hidden className="mt-0.5 size-3.5 shrink-0 text-ink" />
          Truncated: the first {rows} rows are shown. Copy and download cover these rows only; add a LIMIT or a filter to see the rest.
        </p>
      ) : null}
    </div>
  );
}
