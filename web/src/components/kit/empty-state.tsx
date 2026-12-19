import { AlertTriangle, Inbox, Lock, SearchX, X, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "./cn";
import { IconTile, isIconComponent, type IconLike } from "./icon-tile";

/**
 * no-data       - nothing exists yet (offer the create action if the caller may create);
 * no-matches    - data exists but the filter hides all of it (offer to clear the filter);
 * no-permission - the caller lacks the privilege; say which one;
 * error         - loading failed; offer a retry.
 */
export type EmptyKind = "no-data" | "no-matches" | "no-permission" | "error";

const DEFAULTS: Record<EmptyKind, { icon: LucideIcon; title: string }> = {
  "no-data": { icon: Inbox, title: "Nothing here yet" },
  "no-matches": { icon: SearchX, title: "No matches" },
  "no-permission": { icon: Lock, title: "You do not have access" },
  error: { icon: AlertTriangle, title: "Could not load this" },
};

type Props = {
  kind: EmptyKind;
  title?: string;
  description?: ReactNode;
  /** The main call to action (create button, link). Hide it when the caller may not act. */
  action?: ReactNode;
  /** A quieter second action (a docs link, "Import instead"). */
  secondaryAction?: ReactNode;
  /** no-matches: renders a "Clear filters" button. */
  onClearFilters?: () => void;
  /** Replaces the kind's icon (e.g. the area's icon for no-data): a lucide icon, or an element drawn as is. */
  icon?: IconLike;
  compact?: boolean;
  /** Dashed box around the state (inside a page body, not in a card). */
  bordered?: boolean;
};

export function EmptyState({ kind, title, description, action, secondaryAction, onClearFilters, icon, compact = false, bordered = false }: Props) {
  const { icon: fallbackIcon, title: fallback } = DEFAULTS[kind];
  const shown: IconLike = icon ?? fallbackIcon;
  const clear =
    onClearFilters && kind === "no-matches" ? (
      <button
        type="button"
        onClick={onClearFilters}
        className="inline-flex h-7 items-center gap-1 rounded-md border border-border bg-surface px-2.5 text-xs font-medium text-foreground shadow-xs hover:border-muted/40 hover:bg-subtle"
      >
        <X aria-hidden className="size-3.5 text-muted" />
        Clear filters
      </button>
    ) : null;
  const actions = [action, clear, secondaryAction].filter(Boolean);
  return (
    <div
      data-empty={kind}
      role={kind === "error" ? "alert" : undefined}
      className={cn(
        "flex flex-col items-center text-center",
        compact ? "gap-1 px-4 py-6" : "gap-1.5 px-6 py-12",
        bordered && "rounded-lg border border-dashed border-border bg-surface/60",
      )}
    >
      {isIconComponent(shown) ? (
        <span className={cn("relative mb-2 flex items-center justify-center", compact ? "size-10" : "size-14")}>
          {compact ? null : <span aria-hidden className="absolute inset-0 rounded-2xl border border-dashed border-border" />}
          <IconTile
            icon={shown}
            size={compact ? "md" : "xl"}
            tone="muted"
            glyphClassName={cn("stroke-[1.5]", kind === "error" ? "text-destructive" : undefined)}
            className={compact ? undefined : "size-11 rounded-xl"}
          />
        </span>
      ) : (
        <span className="mb-2 flex items-center justify-center">{shown}</span>
      )}
      <p className={cn("font-semibold tracking-tight text-ink", compact ? "text-body" : "text-sm")}>{title ?? fallback}</p>
      {description ? <p className={cn("max-w-md text-muted", compact ? "text-xs" : "text-body")}>{description}</p> : null}
      {actions.length > 0 ? <div className="mt-3 flex flex-wrap items-center justify-center gap-2">{actions.map((node, i) => <span key={i}>{node}</span>)}</div> : null}
    </div>
  );
}
