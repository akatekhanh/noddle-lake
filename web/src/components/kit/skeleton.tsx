import { cn } from "./cn";

/** Placeholder block shown while data loads. */
export function Skeleton({ className }: { className?: string }) {
  return <span aria-hidden className={cn("block animate-pulse rounded bg-subtle motion-reduce:animate-none", className)} />;
}

/** Lines of text loading (detail panels, descriptions); the last line is shorter. */
export function SkeletonText({ lines = 3, className }: { lines?: number; className?: string }) {
  return (
    <div role="status" aria-label="Loading" className={cn("flex flex-col gap-2", className)}>
      {Array.from({ length: lines }, (_, i) => (
        <Skeleton key={i} className={cn("h-3", i === lines - 1 ? "w-2/5" : i % 2 ? "w-11/12" : "w-full")} />
      ))}
    </div>
  );
}

/**
 * Table-shaped loading block for lists that are not a DataTable (DataTable
 * draws its own skeleton rows): a header strip and `rows` 36px rows.
 */
export function SkeletonRows({ rows = 5, columns = 4, className }: { rows?: number; columns?: number; className?: string }) {
  return (
    <div role="status" aria-label="Loading" className={cn("w-full", className)}>
      <div className="flex h-th items-center gap-6 border-b border-border px-3">
        {Array.from({ length: columns }, (_, c) => (
          <Skeleton key={c} className={cn("h-2.5", c === 0 ? "w-24" : "w-14")} />
        ))}
      </div>
      {Array.from({ length: rows }, (_, r) => (
        <div key={r} className="flex h-row items-center gap-6 border-b border-border px-3">
          {Array.from({ length: columns }, (_, c) => (
            <Skeleton key={c} className={cn("h-3.5", c === 0 ? "w-40" : c === columns - 1 ? "ml-auto w-12" : "w-20")} />
          ))}
        </div>
      ))}
    </div>
  );
}
