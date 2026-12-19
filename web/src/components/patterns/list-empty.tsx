import type { ReactNode } from "react";
import { EmptyState } from "@/components/kit";

type Props = {
  /** A search or filter is active: say "no matches" and offer no create action. */
  filtered: boolean;
  /** Plural noun: "workflows". */
  noun: string;
  /** Zero-data explanation. */
  description?: ReactNode;
  /** Create action; pass it only when the caller may create. */
  action?: ReactNode;
  /** Zero-data note for callers who may not create, e.g. "Ask a workspace admin..." */
  noCreateNote?: ReactNode;
  onClear?: () => void;
};

/** Zero-data vs zero-match empty state of a list page. */
export function ListEmpty({ filtered, noun, description, action, noCreateNote, onClear }: Props) {
  if (filtered) {
    return (
      <EmptyState
        kind="no-matches"
        compact
        description={`No ${noun} match the current search and filters.`}
        action={
          onClear ? (
            <button type="button" onClick={onClear} className="text-xs font-medium text-accent hover:underline">
              Clear filters
            </button>
          ) : undefined
        }
      />
    );
  }
  return (
    <EmptyState
      kind="no-data"
      title={`No ${noun} yet`}
      description={
        <>
          {description}
          {!action && noCreateNote ? <span className="mt-1 block">{noCreateNote}</span> : null}
        </>
      }
      action={action}
    />
  );
}
