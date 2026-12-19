"use client";

import { MoreHorizontal, type LucideIcon } from "lucide-react";
import type { MouseEvent, SyntheticEvent } from "react";
import { cn, MenuButton, type MenuAction } from "@/components/kit";

// Hover actions of a tree row: small icon buttons (out of the tab order -
// the row's keys cover them) and a "more" menu. Clicks never reach the row.

type ActionProps = {
  label: string;
  icon: LucideIcon;
  onClick: () => void;
  /** Why the action is off (access cues: disabled with the reason, never hidden). */
  disabledReason?: string | null;
  /** Element holding the reason, for aria-describedby. */
  reasonId?: string;
  /** Label of a disabled action when it differs (e.g. "Cannot insert ..."). */
  disabledLabel?: string;
};

export function RowAction({ label, icon: Icon, onClick, disabledReason, reasonId, disabledLabel }: ActionProps) {
  const disabled = !!disabledReason;
  const name = disabled && disabledLabel ? disabledLabel : label;
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={name}
      aria-disabled={disabled || undefined}
      aria-describedby={disabled ? reasonId : undefined}
      title={disabled && !disabledLabel ? `${label} - ${disabledReason}` : name}
      onClick={(event: MouseEvent) => {
        event.stopPropagation();
        if (!disabled) onClick();
      }}
      onDoubleClick={(event) => event.stopPropagation()}
      className={cn(
        "flex size-6 items-center justify-center rounded",
        disabled ? "cursor-not-allowed text-muted/50" : "text-muted hover:bg-border hover:text-ink",
      )}
    >
      <Icon aria-hidden className="size-3.5" />
    </button>
  );
}

const stop = (event: SyntheticEvent) => event.stopPropagation();

/**
 * The row's "more" menu (kit MenuButton). Its portal's clicks and keys
 * still bubble through React to the row and the tree, so they stop here.
 */
export function RowMenu({ label, items }: { label: string; items: MenuAction[] }) {
  if (items.length === 0) return null;
  return (
    <span onClick={stop} onDoubleClick={stop} onKeyDown={stop} className="flex">
      <MenuButton iconOnly icon={MoreHorizontal} label={label} size="xs" variant="ghost" items={items} />
    </span>
  );
}
