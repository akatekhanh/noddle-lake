import Link from "next/link";
import type { ReactNode } from "react";

type Props = {
  name: ReactNode;
  href?: string;
  /** Muted line(s) stacked under the name: kind, id, comment. */
  secondary?: ReactNode;
  icon?: ReactNode;
};

/** Primary cell of a list row: the name (a link when `href`), secondary info stacked under it. */
export function NameCell({ name, href, secondary, icon }: Props) {
  return (
    <div className={secondary ? "flex min-w-0 items-start gap-2.5" : "flex min-w-0 items-center gap-2.5"}>
      {icon ? <span className={secondary ? "mt-0.5 flex shrink-0" : "flex shrink-0"}>{icon}</span> : null}
      <div className="min-w-0">
        {href ? (
          <Link href={href} onClick={(event) => event.stopPropagation()} className="font-medium break-words text-ink hover:text-accent hover:underline">
            {name}
          </Link>
        ) : (
          <span className="font-medium break-words text-ink">{name}</span>
        )}
        {secondary ? <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px] text-muted">{secondary}</div> : null}
      </div>
    </div>
  );
}
