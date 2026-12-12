import { ChevronsDown, Loader2 } from "lucide-react";
import { Skeleton } from "@/components/kit";

const indent = (level: number) => ({ paddingLeft: `${(level - 1) * 14 + 30}px` });

/** A non-interactive line inside the tree: loading, empty or no access. */
export function TreeNote({ level, text, loading = false }: { level: number; text?: string; loading?: boolean }) {
  return (
    <li role="none" style={indent(level)} className="flex h-7 items-center pr-2 text-xs text-muted">
      {loading ? <Skeleton className="h-3 w-24" /> : text}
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
