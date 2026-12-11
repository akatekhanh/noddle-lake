import { Waves } from "lucide-react";

/** Product mark; `console` names which console this is (e.g. "Account"). */
export function BrandMark({ collapsed, console: consoleName }: { collapsed: boolean; console?: string }) {
  return (
    <span className="flex min-w-0 items-center gap-2">
      <span className="flex size-6 shrink-0 items-center justify-center rounded bg-ink">
        <Waves aria-hidden className="size-3.5 text-ochre" />
      </span>
      {collapsed ? null : (
        <span className="min-w-0 leading-tight">
          <span className="block text-[13px] font-semibold text-ink">Noddle Lake</span>
          {consoleName ? <span className="block truncate text-[10px] tracking-wider text-muted uppercase">{consoleName}</span> : null}
        </span>
      )}
    </span>
  );
}
