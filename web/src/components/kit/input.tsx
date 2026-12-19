import type { ComponentProps } from "react";
import { cn } from "./cn";

/** Focus treatment of every text control: accent border and a soft accent halo. */
export const focusRingClass = "focus:border-accent focus:outline-none focus:ring-[3px] focus:ring-accent/15";

export const controlBaseClass =
  "w-full rounded-md border border-border bg-surface px-2.5 text-foreground shadow-xs transition-[border-color,box-shadow] " +
  "placeholder:text-muted hover:border-muted/40 " +
  focusRingClass +
  " aria-[invalid=true]:border-destructive aria-[invalid=true]:focus:ring-destructive/15 " +
  "read-only:bg-background read-only:shadow-none disabled:cursor-not-allowed disabled:bg-background disabled:opacity-60";

/** Classes of a 30px text control; reuse for native controls styled like Input. */
export const controlClass = `h-control text-body ${controlBaseClass}`;

/** Classes of a 26px text control (toolbars, table cells). */
export const compactControlClass = `h-control-sm text-xs ${controlBaseClass}`;

/**
 * True when a caller's className sets the control's width ("w-36",
 * "sm:w-64"). The kit's default `w-full` is then left out:
 * cn() does not merge, and `w-full` would otherwise win over the caller.
 */
export function setsWidth(className: string | undefined): boolean {
  return !!className && /(^|\s)([a-z0-9]+:)*w-/.test(className);
}

function withoutFullWidth(classes: string): string {
  return classes.replace(/(^|\s)w-full(?=\s|$)/, "$1");
}

type Props = ComponentProps<"input"> & {
  /** Monospace value (ids, paths, expressions). */
  mono?: boolean;
  /** 26px control for toolbars and table cells. */
  compact?: boolean;
};

export function Input({ className, mono = false, compact = false, ...rest }: Props) {
  const base = compact ? compactControlClass : controlClass;
  return <input className={cn(setsWidth(className) ? withoutFullWidth(base) : base, mono && "font-mono", className)} {...rest} />;
}
