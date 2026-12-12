import { ChevronsDown } from "lucide-react";
import { formatCount } from "@/lib/format";
import { Button } from "./button";
import { ErrorBanner } from "./error-banner";

type Props = {
  /** Rows loaded so far. */
  loaded: number;
  /** Plural noun of the rows, e.g. "catalogs". */
  noun: string;
  hasMore: boolean;
  loading: boolean;
  onLoadMore: () => void;
  /** Error of the last "load more" request. */
  error?: unknown;
  compact?: boolean;
};

/**
 * Footer of a server-paged list: how many rows are loaded and a "Load more"
 * button while the server has more. Renders nothing once everything is in.
 */
export function LoadMore({ loaded, noun, hasMore, loading, onLoadMore, error, compact = false }: Props) {
  if (error) return <ErrorBanner error={error} onRetry={onLoadMore} />;
  if (!hasMore) return null;
  return (
    <div className={compact ? "flex items-center gap-2 px-2 py-1" : "flex flex-wrap items-center justify-between gap-2 border-t border-border px-3 py-2"}>
      <span className="text-xs text-muted tabular-nums">
        {formatCount(loaded)} {noun} loaded, more on the server
      </span>
      <Button size="sm" variant={compact ? "ghost" : "secondary"} icon={ChevronsDown} loading={loading} onClick={onLoadMore}>
        Load more
      </Button>
    </div>
  );
}
