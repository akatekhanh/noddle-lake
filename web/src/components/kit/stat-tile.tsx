import type { ReactNode } from "react";
import { cn } from "./cn";
import { IconTile, type IconLike } from "./icon-tile";
import { Skeleton } from "./skeleton";

type Props = {
  label: string;
  value: ReactNode;
  hint?: ReactNode;
  loading?: boolean;
  /** Small soft tile at the top-right: a lucide icon or an element. */
  icon?: IconLike;
  /** Small trend or strip under the value (a Sparkline, a MiniStatusStrip). Real data only. */
  trend?: ReactNode;
  /** Makes the tile a KPI filter toggle (e.g. "Failed 3" filters the list below). */
  onClick?: () => void;
  /** Pressed state of a clickable tile. */
  active?: boolean;
  /** Draws the value in destructive (failures, over quota). */
  alert?: boolean;
  /** Muted unit after the value ("GB", "runs"). */
  unit?: string;
};

export function StatTile({ label, value, hint, loading = false, icon, trend, onClick, active = false, alert = false, unit }: Props) {
  const body = (
    <>
      <div className="flex items-start justify-between gap-2">
        <div className="caps truncate pt-0.5">{label}</div>
        {icon ? <IconTile icon={icon} size="xs" tone={active ? "surface" : "subtle"} className="-mt-0.5 -mr-1" /> : null}
      </div>
      <div className={cn("num mt-1.5 flex items-baseline gap-1 text-xl leading-7 font-semibold tracking-tight", alert ? "text-destructive" : "text-ink")}>
        {loading ? <Skeleton className="my-1 h-5 w-12" /> : value}
        {unit && !loading ? <span className="text-xs font-medium tracking-normal text-muted">{unit}</span> : null}
      </div>
      {trend && !loading ? <div className="mt-1.5">{trend}</div> : null}
      {hint ? <div className="mt-0.5 truncate text-xs text-muted">{hint}</div> : null}
    </>
  );
  const frame = cn(
    "relative block min-w-0 rounded-lg border bg-surface px-4 py-3 text-left shadow-card",
    active ? "border-accent bg-accent-soft ring-1 ring-accent" : "border-border",
  );
  if (onClick) {
    return (
      <button
        type="button"
        aria-pressed={active}
        onClick={onClick}
        className={cn(frame, "w-full transition-[box-shadow,border-color]", !active && "hover:border-muted/40 hover:shadow-raised")}
      >
        {body}
      </button>
    );
  }
  return <div className={frame}>{body}</div>;
}
