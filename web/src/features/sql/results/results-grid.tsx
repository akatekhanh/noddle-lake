import { cn } from "@/components/kit";
import type { QueryResult } from "@/lib/gateway/run-query";
import { cellText, isNumericType } from "./cells";

/**
 * Query results: an inner two-axis scroll box with a sticky header row and a
 * sticky row-number column. NULL is shown as an italic marker, numbers are
 * right-aligned with tabular numerals, and long text is cut with the full
 * value in the tooltip.
 */
export function ResultsGrid({ result }: { result: QueryResult }) {
  const numeric = result.columns.map((column) => isNumericType(column.type));
  return (
    <div className="max-h-[60dvh] overflow-auto rounded-md border border-parchment">
      <table aria-label="Query results" className="border-separate border-spacing-0 text-xs">
        <thead>
          <tr>
            <th scope="col" className="sticky top-0 left-0 z-20 h-8 border-r border-b border-parchment bg-parchment px-2 text-right font-normal text-muted">
              #
            </th>
            {result.columns.map((column, index) => (
              <th
                key={`${column.name}-${index}`}
                scope="col"
                className={cn(
                  "sticky top-0 z-10 h-8 border-b border-parchment bg-background px-3 whitespace-nowrap",
                  numeric[index] ? "text-right" : "text-left",
                )}
              >
                <span className="font-semibold text-ink">{column.name}</span>{" "}
                <span className="font-mono text-[10px] font-normal text-muted">{column.type}</span>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {result.rows.map((row, rowIndex) => (
            <tr key={rowIndex} className="hover:bg-parchment/30">
              <th scope="row" className="sticky left-0 z-[5] border-r border-b border-parchment bg-parchment px-2 text-right font-normal text-muted tabular-nums">
                {rowIndex + 1}
              </th>
              {row.map((value, index) => (
                <td
                  key={index}
                  className={cn(
                    "max-w-[24rem] truncate border-b border-parchment px-3 py-1.5 font-mono whitespace-nowrap text-foreground",
                    numeric[index] && "text-right tabular-nums",
                  )}
                  title={value === null ? "NULL" : cellText(value)}
                >
                  {value === null || value === undefined ? <span className="text-muted italic">NULL</span> : cellText(value)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
