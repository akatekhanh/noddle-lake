import { ChevronRight } from "lucide-react";
import Link from "next/link";
import { cn } from "./cn";

export type Crumb = { label: string; href?: string; mono?: boolean };

/** Parent path above a page or panel title; the last crumb is the current page and is not a link. */
export function Breadcrumbs({ items, className }: { items: Crumb[]; className?: string }) {
  if (items.length === 0) return null;
  return (
    <nav aria-label="Breadcrumb" className={cn("min-w-0", className)}>
      <ol className="flex min-w-0 flex-wrap items-center gap-0.5 text-xs text-muted">
        {items.map((item, index) => {
          const last = index === items.length - 1;
          return (
            <li key={`${item.label}-${index}`} className="flex min-w-0 items-center gap-0.5">
              {item.href && !last ? (
                <Link href={item.href} className={cn("truncate rounded px-0.5 hover:text-ink hover:underline", item.mono && "ident")}>
                  {item.label}
                </Link>
              ) : (
                <span aria-current={last ? "page" : undefined} className={cn("truncate px-0.5", last && "text-foreground", item.mono && "ident")}>
                  {item.label}
                </span>
              )}
              {last ? null : <ChevronRight aria-hidden className="size-3 shrink-0 text-muted/70" />}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
