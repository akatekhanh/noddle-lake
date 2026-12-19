"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
import { SeriesKey } from "./series-style";

// Shared pieces of the SVG charts: a size hook (charts redraw to their
// container), the legend row and the tooltip. Labels are data - they are
// rendered as React text, never as HTML.

/** Fallback size where layout is unknown (tests, first paint). */
const FALLBACK = { width: 480, height: 240 };

export function useSize<T extends HTMLElement>() {
  const ref = useRef<T | null>(null);
  const [size, setSize] = useState(FALLBACK);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const box = entries[0]?.contentRect;
      if (box && box.width > 0 && box.height > 0) setSize({ width: Math.round(box.width), height: Math.round(box.height) });
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return { ref, ...size };
}

export type LegendItem = { label: string; index: number };

/** One row of series keys above the plot; mirrors the marks (line or swatch). */
export function Legend({ items, shape }: { items: LegendItem[]; shape: "line" | "rect" }) {
  if (items.length < 2) return null;
  return (
    <ul aria-label="Legend" className="flex flex-wrap items-center gap-x-3 gap-y-1 text-2xs text-muted">
      {items.map((item) => (
        <li key={`${item.index}-${item.label}`} className="flex items-center gap-1.5">
          <SeriesKey index={item.index} shape={shape} />
          <span className="max-w-[16rem] truncate text-foreground">{item.label}</span>
        </li>
      ))}
    </ul>
  );
}

export type TooltipRow = { label: string; value: string; index: number };

/** The hover readout: the heading (x or category), then every series at it, value first. */
export function ChartTooltip({ x, y, width, heading, rows, shape }: { x: number; y: number; width: number; heading: string; rows: TooltipRow[]; shape: "line" | "rect" }) {
  const left = Math.min(Math.max(8, x + 12), Math.max(8, width - 180));
  return (
    <div
      role="tooltip"
      className="pointer-events-none absolute z-10 min-w-32 max-w-60 rounded-md border border-border bg-surface px-2.5 py-1.5 text-2xs shadow-md"
      style={{ left, top: Math.max(0, y) }}
    >
      <div className="mb-1 font-medium text-muted">{heading}</div>
      <ul className="space-y-0.5">
        {rows.map((r) => (
          <li key={`${r.index}-${r.label}`} className="flex items-center gap-1.5">
            <SeriesKey index={r.index} shape={shape} />
            <span className="num font-semibold text-ink">{r.value}</span>
            <span className="truncate text-muted">{r.label}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** A plot that fills its card: a measured box, the legend above it. */
export function PlotBox({ legend, children }: { legend?: ReactNode; children: (size: { width: number; height: number }) => ReactNode }) {
  const { ref, width, height } = useSize<HTMLDivElement>();
  return (
    <div className="flex h-full min-h-0 flex-col gap-1.5">
      {legend}
      <div ref={ref} className="relative min-h-0 flex-1">
        {children({ width, height })}
      </div>
    </div>
  );
}
