import type { ReactNode } from "react";
import { cn } from "./cn";
import { IconTile, type IconLike } from "./icon-tile";

type Props = {
  title?: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  footer?: ReactNode;
  /** No body padding - for tables that run edge to edge. */
  flush?: boolean;
  /** Icon before the title, drawn in a small soft tile: a lucide icon, or an element such as an ObjectIcon. */
  icon?: IconLike;
  /** Real count after the title (rows, members). */
  count?: number;
  /** Body padding when not flush: sm 12px, md 16px (default). */
  padding?: "sm" | "md";
  /** Lifts the card on hover (cards that are links or open something). */
  interactive?: boolean;
  className?: string;
  children: ReactNode;
};

// overflow-clip (not hidden/auto) keeps sticky table headers working against
// the main scroll container.
export function Card({ title, description, actions, footer, flush = false, icon, count, padding = "md", interactive = false, className, children }: Props) {
  return (
    <section
      className={cn(
        "overflow-clip rounded-lg border border-border bg-surface shadow-card",
        interactive && "transition-[box-shadow,border-color] hover:border-muted/40 hover:shadow-raised",
        className,
      )}
    >
      {title || actions ? (
        <div className="flex min-h-11 flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-2">
          <div className="flex min-w-0 items-center gap-2.5">
            {icon ? <IconTile icon={icon} size="sm" tone="subtle" /> : null}
            <div className="min-w-0">
              {title ? (
                <h2 className="flex items-center gap-1.5 text-body font-semibold tracking-tight text-ink">
                  {title}
                  {count !== undefined ? <span className="num rounded-full bg-subtle px-1.5 text-2xs leading-4 font-medium text-foreground">{count}</span> : null}
                </h2>
              ) : null}
              {description ? <p className="text-xs text-muted">{description}</p> : null}
            </div>
          </div>
          {actions ? <div className="flex items-center gap-1.5">{actions}</div> : null}
        </div>
      ) : null}
      <div className={flush ? undefined : padding === "sm" ? "p-3" : "p-4"}>{children}</div>
      {footer ? <div className="border-t border-border bg-background px-4 py-2 text-xs text-muted">{footer}</div> : null}
    </section>
  );
}
