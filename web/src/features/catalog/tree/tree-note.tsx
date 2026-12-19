import { ChevronsDown, Loader2, RotateCw } from "lucide-react";
import { Skeleton } from "@/components/kit";
import { noteIndent } from "./tree-row";

const indent = (level: number) => ({ paddingLeft: `${noteIndent(level)}px` });

/** A non-interactive line inside the tree: loading skeletons, empty or no access. */
export function TreeNote({ level, text, loading = false }: { level: number; text?: string; loading?: boolean }) {
  if (loading) {
    return (
      <li role="none" style={indent(level)} className="flex flex-col gap-1.5 py-1.5 pr-2">
        <span className="sr-only">Loading</span>
        <Skeleton className="h-3 w-28" />
        <Skeleton className="h-3 w-20" />
        <Skeleton className="h-3 w-24" />
      </li>
    );
  }
  return (
    <li role="none" style={indent(level)} className="flex min-h-7 items-center py-1 pr-2 text-xs text-muted">
      {text}
    </li>
  );
}

/** A failed level, with Retry. */
export function TreeError({ level, text, onRetry }: { level: number; text: string; onRetry: () => void }) {
  return (
    <li role="none" style={indent(level)} className="flex h-7 items-center gap-2 pr-2 text-xs text-destructive">
      {text}
      <button type="button" onClick={onRetry} className="inline-flex items-center gap-1 rounded px-1 font-medium text-accent hover:underline">
        <RotateCw aria-hidden className="size-3" />
        Retry
      </button>
    </li>
  );
}

/** "Load more" at the end of a server-paged tree level. */
export function TreeMore({ level, noun, loading, onLoadMore }: { level: number; noun: string; loading: boolean; onLoadMore: () => void }) {
  const Icon = loading ? Loader2 : ChevronsDown;
  return (
    <li role="none" style={indent(level)} className="flex h-7 items-center pr-2">
      <button
        type="button"
        onClick={onLoadMore}
        disabled={loading}
        className="inline-flex items-center gap-1 rounded px-1 text-xs font-medium text-accent hover:underline disabled:opacity-60"
      >
        <Icon aria-hidden className={loading ? "size-3.5 animate-spin" : "size-3.5"} />
        Load more {noun}
      </button>
    </li>
  );
}
