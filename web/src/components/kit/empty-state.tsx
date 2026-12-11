import { AlertTriangle, Inbox, Lock, SearchX, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "./cn";

/**
 * no-data       - nothing exists yet (offer the create action if the caller may create);
 * no-matches    - data exists but the filter hides all of it;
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
  action?: ReactNode;
  compact?: boolean;
};

export function EmptyState({ kind, title, description, action, compact = false }: Props) {
  const { icon: Icon, title: fallback } = DEFAULTS[kind];
  return (
    <div
      data-empty={kind}
      role={kind === "error" ? "alert" : undefined}
      className={cn("flex flex-col items-center text-center", compact ? "gap-1.5 px-4 py-6" : "gap-2 px-6 py-12")}
    >
      <span className="flex size-9 items-center justify-center rounded-full bg-parchment">
        <Icon aria-hidden className={cn("size-4", kind === "error" ? "text-destructive" : "text-ink")} />
      </span>
      <p className="text-[13px] font-semibold text-ink">{title ?? fallback}</p>
      {description ? <p className="max-w-md text-xs text-muted">{description}</p> : null}
      {action ? <div className="mt-1">{action}</div> : null}
    </div>
  );
}
