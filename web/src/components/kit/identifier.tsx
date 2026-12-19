import type { ReactNode } from "react";
import { cn } from "./cn";
import { CopyButton } from "./copy-button";

/** Inline code span: a SQL keyword, a config key, a short expression. */
export function InlineCode({ children, className }: { children: ReactNode; className?: string }) {
  return <code className={cn("rounded bg-subtle px-1 py-px text-[12px] text-ink", className)}>{children}</code>;
}

type Props = {
  /** The identifier itself: an id, a three-part name, a hash. */
  value: string;
  /** Shows a copy button after the value. */
  copy?: boolean;
  /** Accessible name of the copy button, e.g. "Copy table name". */
  copyLabel?: string;
  /** Cut long values with an ellipsis (the full value stays in the title and the copy). */
  truncate?: boolean;
  /** Muted, for secondary ids next to a display name. */
  muted?: boolean;
  className?: string;
};

/** Monospace identifier with tabular digits and an optional copy button. */
export function Identifier({ value, copy = false, copyLabel, truncate = false, muted = false, className }: Props) {
  return (
    <span className={cn("inline-flex max-w-full min-w-0 items-center gap-0.5 align-middle", className)}>
      <span title={truncate ? value : undefined} className={cn("ident", truncate ? "truncate" : "break-all", muted ? "text-muted" : "text-ink")}>
        {value}
      </span>
      {copy ? <CopyButton value={value} label={copyLabel ?? `Copy ${value}`} /> : null}
    </span>
  );
}
