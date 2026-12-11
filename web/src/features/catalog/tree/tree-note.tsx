import { Skeleton } from "@/components/kit";

/** A non-interactive line inside the tree: loading, empty or no access. */
export function TreeNote({ level, text, loading = false }: { level: number; text?: string; loading?: boolean }) {
  return (
    <li role="none" style={{ paddingLeft: `${(level - 1) * 14 + 30}px` }} className="flex h-7 items-center pr-2 text-xs text-muted">
      {loading ? <Skeleton className="h-3 w-24" /> : text}
    </li>
  );
}
