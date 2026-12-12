"use client";

import { useId, useState, type PointerEvent } from "react";
import { formatTimeOfDay } from "./time";

// A one-series sparkline in ink (P-UI-01: data marks stay neutral): a 2px line over a
// recessive baseline, a hover crosshair with the nearest sample's time and
// value, and a visually hidden table of the same points for screen readers.
// One series, so no legend; the label above names it.

export type SparkPoint = { at: number; value: number };

type Props = {
  label: string;
  points: SparkPoint[];
  format: (value: number) => string;
  /** Fixed y maximum (e.g. 100 for percentages); otherwise the data's max. */
  max?: number;
};

const W = 240;
const H = 44;
const PAD = 3;

export function Sparkline({ label, points, format, max }: Props) {
  const [hover, setHover] = useState<number | null>(null);
  const tableId = useId();
  const latest = points.at(-1);
  if (points.length === 0 || !latest) {
    return (
      <figure className="flex flex-col gap-1">
        <figcaption className="text-[11px] font-medium text-muted">{label}</figcaption>
        <p className="text-xs text-muted">No samples in this window.</p>
      </figure>
    );
  }
  const t0 = points[0]!.at;
  const span = Math.max(1, latest.at - t0);
  const top = Math.max(max ?? 0, ...points.map((p) => p.value), 1);
  const x = (at: number) => PAD + ((at - t0) / span) * (W - 2 * PAD);
  const y = (value: number) => H - PAD - (value / top) * (H - 2 * PAD);
  const path = points.map((p, i) => `${i === 0 ? "M" : "L"}${x(p.at).toFixed(1)},${y(p.value).toFixed(1)}`).join(" ");
  const shown = hover === null ? latest : points[hover]!;
  const values = points.map((p) => p.value);

  const onMove = (event: PointerEvent<SVGSVGElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    if (box.width === 0) return;
    const at = t0 + ((event.clientX - box.left) / box.width) * span;
    let nearest = 0;
    points.forEach((p, i) => {
      if (Math.abs(p.at - at) < Math.abs(points[nearest]!.at - at)) nearest = i;
    });
    setHover(nearest);
  };

  return (
    <figure className="flex flex-col gap-1">
      <figcaption className="flex items-baseline justify-between gap-2 text-[11px]">
        <span className="font-medium text-muted">{label}</span>
        <span className="text-foreground tabular-nums">
          {format(shown.value)}
          <span className="ml-1 text-muted">{hover === null ? "latest" : formatTimeOfDay(shown.at)}</span>
        </span>
      </figcaption>
      <svg
        viewBox={`0 0 ${W} ${H}`}
        preserveAspectRatio="none"
        role="img"
        aria-label={`${label}: latest ${format(latest.value)}, low ${format(Math.min(...values))}, high ${format(Math.max(...values))}`}
        aria-describedby={tableId}
        className="h-11 w-full touch-none text-ink"
        onPointerMove={onMove}
        onPointerLeave={() => setHover(null)}
      >
        <line x1={PAD} x2={W - PAD} y1={H - PAD} y2={H - PAD} className="stroke-border" strokeWidth={1} vectorEffect="non-scaling-stroke" />
        <path d={path} fill="none" stroke="currentColor" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
        {hover !== null ? (
          <line
            x1={x(shown.at)}
            x2={x(shown.at)}
            y1={PAD}
            y2={H - PAD}
            stroke="currentColor"
            strokeOpacity={0.35}
            strokeWidth={1}
            vectorEffect="non-scaling-stroke"
          />
        ) : null}
      </svg>
      <table id={tableId} className="sr-only">
        <caption>{label}</caption>
        <tbody>
          {points.map((p) => (
            <tr key={p.at}>
              <th scope="row">{formatTimeOfDay(p.at)}</th>
              <td>{format(p.value)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}
