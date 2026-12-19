import Link from "next/link";
import { cn } from "../cn";
import { LakeMark } from "./lake-mark";

/**
 * Product mark; `console` names which console this is (e.g. "Account").
 * With `href` the mark is a link to the console's start page.
 */
export function BrandMark({ collapsed, console: consoleName, href }: { collapsed: boolean; console?: string; href?: string }) {
  const body = (
    <>
      <LakeMark className="size-7" />
      {collapsed ? null : (
        <span className="min-w-0 leading-tight">
          <span className="block text-body font-semibold tracking-tight text-ink">Noddle Lake</span>
          {consoleName ? <span className="block truncate text-[10px] font-medium tracking-wider text-muted uppercase">{consoleName}</span> : null}
        </span>
      )}
    </>
  );
  const frame = cn("flex min-w-0 items-center gap-2.5", href && "-m-1 rounded-lg p-1 transition-colors hover:bg-subtle");
  if (!href) return <span className={frame}>{body}</span>;
  return (
    <Link href={href} aria-label={consoleName ? `Noddle Lake ${consoleName} home` : "Noddle Lake home"} className={frame}>
      {body}
    </Link>
  );
}
