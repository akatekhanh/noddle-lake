import type { ReactNode } from "react";
import { Breadcrumbs, type Crumb } from "./breadcrumbs";
import { cn } from "./cn";
import { IconTile, isIconComponent, type IconLike } from "./icon-tile";
import { FactsStrip, type KeyValue } from "./key-value";

type Props = {
  title: ReactNode;
  /**
   * The page's icon: a lucide icon (drawn in a bordered 36px tile) or an
   * element such as `<ObjectIcon kind="table" size="lg" />`, rendered as is.
   */
  icon?: IconLike;
  /** Small line above the title, e.g. the parent path. Prefer `breadcrumbs` for links. */
  eyebrow?: ReactNode;
  /** Linked parent path above the title (replaces the eyebrow when both are set). */
  breadcrumbs?: Crumb[];
  description?: ReactNode;
  /** Compact facts strip under the title: a node, or label/value pairs rendered as a FactsStrip. */
  facts?: ReactNode | KeyValue[];
  /** Inline after the title: a StatusPill, chips, a copy button. */
  badges?: ReactNode;
  actions?: ReactNode;
  /** Bottom border under the header (detail pages with tabs below use the tab bar's border instead). */
  divider?: boolean;
  /** sm: 15px title, 28px tile - for sub-pages and panels; md (default): 18px title, 36px tile. */
  size?: "sm" | "md";
};

export function PageHeader({ title, icon, eyebrow, breadcrumbs, description, facts, badges, actions, divider = false, size = "md" }: Props) {
  const factsNode = Array.isArray(facts) ? <FactsStrip items={facts as KeyValue[]} /> : facts;
  const small = size === "sm";
  const lifted = Boolean(breadcrumbs?.length || eyebrow);
  // Grid: [icon] [title + actions]; the description and facts sit under
  // the title on wide screens and take the full width on phones. Title and
  // actions share a wrapping row: the title keeps at least 12rem (or the
  // whole row on a narrower screen), so on phones the actions wrap under it
  // instead of squeezing it into a narrow column.
  const rowHeight = icon && !lifted ? (small ? "min-h-7" : "min-h-9") : undefined;
  return (
    <header
      className={cn(
        "grid items-start gap-y-1",
        icon ? "grid-cols-[auto_minmax(0,1fr)]" : "grid-cols-[minmax(0,1fr)]",
        small ? "gap-x-2.5" : "gap-x-3",
        divider ? "mb-4 border-b border-border pb-4" : "pb-4",
      )}
    >
      {icon ? (
        isIconComponent(icon) ? (
          <IconTile icon={icon} size={small ? "md" : "lg"} tone="surface" className={cn("sm:row-span-2", lifted && "mt-1")} />
        ) : (
          <span className={cn("flex shrink-0 items-center sm:row-span-2", lifted && "mt-1")}>{icon}</span>
        )
      ) : null}
      <div className="flex min-w-0 flex-wrap items-start justify-between gap-x-3 gap-y-2">
        <div data-slot="page-title" className="min-w-[min(100%,12rem)] flex-1">
          {breadcrumbs && breadcrumbs.length > 0 ? (
            <Breadcrumbs items={breadcrumbs} className="mb-0.5" />
          ) : eyebrow ? (
            <div className="truncate text-xs text-muted">{eyebrow}</div>
          ) : null}
          <div className={cn("flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1", rowHeight)}>
            <h1 className={cn("font-semibold tracking-tight break-words text-ink", small ? "text-[15px] leading-6" : "text-lg leading-7")}>{title}</h1>
            {badges ? <div className="flex flex-wrap items-center gap-1.5">{badges}</div> : null}
          </div>
        </div>
        {actions ? (
          <div data-slot="page-actions" className={cn("flex max-w-full flex-wrap items-center gap-1.5", rowHeight ?? "pt-0.5")}>
            {actions}
          </div>
        ) : null}
      </div>
      {description || factsNode ? (
        <div className={cn("min-w-0", icon ? "col-span-2 sm:col-span-1 sm:col-start-2" : "")}>
          {description ? <p className="max-w-3xl text-body text-muted">{description}</p> : null}
          {factsNode ? <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted">{factsNode}</div> : null}
        </div>
      ) : null}
    </header>
  );
}
