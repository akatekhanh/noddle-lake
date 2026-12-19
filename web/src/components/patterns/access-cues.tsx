"use client";

import { Lock } from "lucide-react";
import type { ReactNode } from "react";
import { Chip, cn, EmptyState } from "@/components/kit";
import { Hint } from "./hint";

// Permission cues (architecture.yaml#web_app.access_cues): the console shows
// what the caller may do before they try. Pure presentation - the facts come
// from features/permissions (useAccess) or an object's browse_only flag.

/** Tooltip of a browse-only object in lists, trees and schema browsers. */
export const BROWSE_ONLY_HINT = "Browse only - you can see metadata, not data. Ask for USE CATALOG / USE SCHEMA / SELECT.";

type MarkProps = { label?: string; className?: string };

/** Small lock after a browse-only object's name, with the reason in a tooltip. */
export function BrowseOnlyMark({ label = BROWSE_ONLY_HINT, className }: MarkProps) {
  return (
    <Hint label={label}>
      <span tabIndex={0} role="img" aria-label={label} data-browse-only className={cn("inline-flex shrink-0 items-center rounded text-muted", className)}>
        <Lock aria-hidden className="size-3" />
      </span>
    </Hint>
  );
}

/** A name that is muted with a lock when the caller sees it through BROWSE only. */
export function BrowseOnlyName({ name, browseOnly, className }: { name: ReactNode; browseOnly?: boolean; className?: string }) {
  if (!browseOnly) return <span className={cn("font-medium text-ink", className)}>{name}</span>;
  return (
    <span className={cn("inline-flex min-w-0 items-center gap-1.5 font-medium text-muted", className)}>
      <span className="min-w-0 break-all">{name}</span>
      <BrowseOnlyMark />
    </span>
  );
}

/**
 * full    - data or usage privileges (listed as chips);
 * no-data - MANAGE or ownership without data access;
 * browse  - metadata only;
 * unknown - not known yet (renders nothing unless loading).
 */
export type AccessStanding = "full" | "no-data" | "browse" | "unknown";

type ChipsProps = {
  standing: AccessStanding;
  /** Privileges to show as chips, in order (e.g. SELECT, MODIFY, MANAGE). */
  privileges: readonly string[];
  loading?: boolean;
  /** Tooltip on the browse / no-data chip. */
  hint?: string;
  /** Extra chip after the privileges, e.g. "owner". */
  extra?: ReactNode;
};

/** "Your access" cue for a page header: privilege chips, "Browse only" or "No data access". */
export function AccessChips({ standing, privileges, loading = false, hint, extra }: ChipsProps) {
  if (loading) return <span className="text-xs text-muted">Checking...</span>;
  if (standing === "unknown") return <span className="text-xs text-muted">-</span>;
  const lockChip = (text: string, tip: string) => (
    <Hint label={tip}>
      <span tabIndex={0} className="inline-flex rounded">
        <Chip icon={Lock} tone="outline">
          {text}
        </Chip>
      </span>
    </Hint>
  );
  return (
    <span className="inline-flex flex-wrap items-center gap-1" aria-label="Your access">
      {standing === "browse" ? lockChip("Browse only", hint ?? BROWSE_ONLY_HINT) : null}
      {standing === "no-data" ? lockChip("No data access", hint ?? "MANAGE and ownership let you grant and drop, not read data.") : null}
      {privileges.map((privilege) => (
        <Chip key={privilege} tone={privilege === "MANAGE" ? "outline" : "soft"} mono>
          {privilege}
        </Chip>
      ))}
      {extra}
    </span>
  );
}

type LockedProps = {
  /** The missing privilege, e.g. SELECT. */
  privilege: string;
  /** The securable named in the message, e.g. "demo.sales.orders". */
  securable: string;
  /** Who to ask: "Ask its owner admin or a catalog admin." */
  ask: string;
  /** What the caller can still do, e.g. "You can still see its metadata." */
  note?: string;
  action?: ReactNode;
  compact?: boolean;
};

/**
 * In place of a refused load (PERMISSION_DENIED) or a section the caller
 * may not use: names the missing privilege, the securable and who to ask.
 * Never shows the raw server error.
 */
export function LockedState({ privilege, securable, ask, note, action, compact = false }: LockedProps) {
  return (
    <EmptyState
      kind="no-permission"
      compact={compact}
      title={`You don't have ${privilege} on ${securable}`}
      description={note ? `${ask} ${note}` : ask}
      action={action}
    />
  );
}
