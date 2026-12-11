import type { ReactNode } from "react";
import { cn } from "./cn";

type Props = {
  title?: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  footer?: ReactNode;
  /** No body padding - for tables that run edge to edge. */
  flush?: boolean;
  className?: string;
  children: ReactNode;
};

// overflow-clip (not hidden/auto) keeps sticky table headers working against
// the main scroll container.
export function Card({ title, description, actions, footer, flush = false, className, children }: Props) {
  return (
    <section className={cn("overflow-clip rounded-lg border border-parchment bg-background", className)}>
      {title || actions ? (
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-parchment px-4 py-2.5">
          <div className="min-w-0">
            {title ? <h2 className="text-[13px] font-semibold text-ink">{title}</h2> : null}
            {description ? <p className="text-xs text-muted">{description}</p> : null}
          </div>
          {actions ? <div className="flex items-center gap-2">{actions}</div> : null}
        </div>
      ) : null}
      <div className={flush ? undefined : "p-4"}>{children}</div>
      {footer ? <div className="border-t border-parchment px-4 py-2">{footer}</div> : null}
    </section>
  );
}
