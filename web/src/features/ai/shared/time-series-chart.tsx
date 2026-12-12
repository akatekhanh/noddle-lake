"use client";

import { useId, useState, type PointerEvent } from "react";

// One measure over time as a line in ink (P-UI-01 neutral data marks, one series
// so no legend: the caption names it). Different measures get their own
// chart - never a second y-axis. Recessive gridlines at 0, half and max; a
// hover crosshair with a dot and a tooltip on the nearest bucket; the same
// points as a visually hidden table for screen readers. Marks are drawn in
// a stretched SVG with non-scaling strokes; text stays HTML so it never
// distorts.

export type SeriesPoint = { at: number; value: number };

type Props = {
  label: string;
  points: SeriesPoint[];
  format: (value: number) => string;
  formatTime: (at: number) => string;
  /** Extra tooltip lines for a point (e.g. input and output tokens). */
  details?: (point: SeriesPoint) => string[];
};

const W = 600;
const H = 120;

export function TimeSeriesChart({ label, points, format, formatTime, details }: Props) {
  const [hover, setHover] = useState<number | null>(null);
  const tableId = useId();
  const sorted = [...points].sort((a, b) => a.at - b.at);
  const first = sorted[0];
  const last = sorted.at(-1);
  if (!first || !last) {
    return (
      <figure className="flex flex-col gap-1 rounded-lg border border-border bg-surface p-3">
        <figcaption className="text-xs font-semibold text-ink">{label}</figcaption>
        <p className="py-6 text-center text-xs text-muted">No calls in this window.</p>
      </figure>
    );
  }
  const span = Math.max(1, last.at - first.at);
  const top = niceMax(Math.max(...sorted.map((p) => p.value)));
  const xPct = (at: number) => (sorted.length === 1 ? 50 : ((at - first.at) / span) * 100);
  const yPct = (value: number) => 100 - (value / top) * 100;
  const path = sorted.map((p, i) => `${i === 0 ? "M" : "L"}${((xPct(p.at) / 100) * W).toFixed(1)},${((yPct(p.value) / 100) * H).toFixed(1)}`).join(" ");
  const shown = hover === null ? null : sorted[hover]!;
  const total = sorted.reduce((sum, p) => sum + p.value, 0);

  const onMove = (event: PointerEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    if (box.width === 0) return;
    const at = first.at + ((event.clientX - box.left) / box.width) * span;
    let nearest = 0;
    sorted.forEach((p, i) => {
      if (Math.abs(p.at - at) < Math.abs(sorted[nearest]!.at - at)) nearest = i;
    });
    setHover(nearest);
  };

  return (
    <figure className="flex flex-col gap-2 rounded-lg border border-border bg-surface p-3">
      <figcaption className="flex items-baseline justify-between gap-2 text-xs">
        <span className="font-semibold text-ink">{label}</span>
        <span className="text-muted tabular-nums">peak {format(Math.max(...sorted.map((p) => p.value)))}</span>
      </figcaption>
      <div className="flex gap-2">
        <div aria-hidden className="flex h-28 w-12 shrink-0 flex-col justify-between text-right text-[10px] text-muted tabular-nums">
          <span>{format(top)}</span>
          <span>{format(top / 2)}</span>
          <span>0</span>
        </div>
        <div className="relative h-28 min-w-0 flex-1 touch-none" onPointerMove={onMove} onPointerLeave={() => setHover(null)}>
          <svg
            viewBox={`0 0 ${W} ${H}`}
            preserveAspectRatio="none"
            role="img"
            aria-label={`${label}: ${sorted.length} buckets, peak ${format(Math.max(...sorted.map((p) => p.value)))}, latest ${format(last.value)}`}
            aria-describedby={tableId}
            className="absolute inset-0 size-full overflow-visible text-ink"
          >
            {[0, 0.5, 1].map((f) => (
              <line key={f} x1={0} x2={W} y1={f * H} y2={f * H} className="stroke-border" strokeWidth={1} vectorEffect="non-scaling-stroke" />
            ))}
            <path d={path} fill="none" stroke="currentColor" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
            {shown ? (
              <line
                x1={(xPct(shown.at) / 100) * W}
                x2={(xPct(shown.at) / 100) * W}
                y1={0}
                y2={H}
                stroke="currentColor"
                strokeOpacity={0.35}
                strokeWidth={1}
                vectorEffect="non-scaling-stroke"
              />
            ) : null}
          </svg>
          {shown ? (
            <>
              <span
                aria-hidden
                className="pointer-events-none absolute size-2 -translate-x-1/2 -translate-y-1/2 rounded-full bg-ink ring-2 ring-surface"
                style={{ left: `${xPct(shown.at)}%`, top: `${yPct(shown.value)}%` }}
              />
              <div
                role="tooltip"
                className="pointer-events-none absolute top-0 z-10 rounded-md border border-border bg-surface px-2 py-1 text-[11px] whitespace-nowrap shadow-panel"
                style={xPct(shown.at) > 60 ? { right: `${100 - xPct(shown.at) + 2}%` } : { left: `${xPct(shown.at) + 2}%` }}
              >
                <div className="text-muted">{formatTime(shown.at)}</div>
                <div className="font-semibold text-ink tabular-nums">{format(shown.value)}</div>
                {(details?.(shown) ?? []).map((line) => (
                  <div key={line} className="text-foreground tabular-nums">
                    {line}
                  </div>
                ))}
              </div>
            </>
          ) : null}
        </div>
      </div>
      <div aria-hidden className="flex justify-between pl-14 text-[10px] text-muted tabular-nums">
        <span>{formatTime(first.at)}</span>
        {sorted.length > 2 ? <span>{formatTime(sorted[Math.floor(sorted.length / 2)]!.at)}</span> : null}
        <span>{formatTime(last.at)}</span>
      </div>
      <table id={tableId} className="sr-only">
        <caption>
          {label} (total {format(total)})
        </caption>
        <tbody>
          {sorted.map((p) => (
            <tr key={p.at}>
              <th scope="row">{formatTime(p.at)}</th>
              <td>{format(p.value)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}

/** A round axis maximum at or above `value` (1, 2 or 5 times a power of ten). */
export function niceMax(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 1;
  const power = 10 ** Math.floor(Math.log10(value));
  for (const step of [1, 2, 5, 10]) if (step * power >= value) return step * power;
  return 10 * power;
}
