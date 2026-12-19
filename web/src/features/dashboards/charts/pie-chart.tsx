"use client";

import { useId, useState } from "react";
import type { Slice } from "../aggregate";
import { formatValue } from "../scale";
import { ChartTooltip, Legend, PlotBox } from "./chart-parts";
import { ChartDefs, fillProps } from "./series-style";

// Part-to-whole at a glance: a donut of at most four slices (the tail is
// folded into Other), a 2px surface gap between slices, the legend naming
// every slice and a tooltip with value and share. Close values read better
// as bars - the builder says so.

function arc(cx: number, cy: number, r: number, inner: number, a0: number, a1: number): string {
  const large = a1 - a0 > Math.PI ? 1 : 0;
  const p = (radius: number, a: number) => [cx + radius * Math.sin(a), cy - radius * Math.cos(a)].join(",");
  if (a1 - a0 >= Math.PI * 2 - 1e-6) {
    // A full ring: two halves (one arc cannot start and end at one point).
    return `${arc(cx, cy, r, inner, 0, Math.PI)} ${arc(cx, cy, r, inner, Math.PI, Math.PI * 2)}`;
  }
  return `M${p(r, a0)} A${r},${r} 0 ${large} 1 ${p(r, a1)} L${p(inner, a1)} A${inner},${inner} 0 ${large} 0 ${p(inner, a0)} Z`;
}

function Donut({ slices, label, width, height }: { slices: Slice[]; label: string; width: number; height: number }) {
  const uid = useId().replaceAll(":", "");
  const [active, setActive] = useState<number | null>(null);
  const total = slices.reduce((a, s) => a + s.value, 0);
  const r = Math.max(24, Math.min(width, height) / 2 - 6);
  const cx = width / 2;
  const cy = height / 2;
  const share = (v: number) => (total > 0 ? `${Math.round((v / total) * 100)}%` : "-");
  const turn = (v: number) => (total > 0 ? (v / total) * Math.PI * 2 : 0);
  const starts = slices.map((_, i) => slices.slice(0, i).reduce((a, s) => a + turn(s.value), 0));
  const arcs = slices.map((s, i) => {
    const a0 = starts[i]!;
    const a1 = a0 + turn(s.value);
    return { s, i, d: arc(cx, cy, r, r * 0.6, a0, a1), mid: (a0 + a1) / 2 };
  });
  const hovered = active === null ? null : arcs[active];
  return (
    <>
      <svg role="img" aria-label={`${label}: ${slices.map((s) => `${s.label} ${share(s.value)}`).join(", ")}`} width={width} height={height} className="block">
        <ChartDefs uid={uid} />
        {arcs.map(({ s, i, d }) => (
          <path
            key={s.label}
            d={d}
            strokeWidth={2}
            {...fillProps(i, uid)}
            className={`${fillProps(i, uid).className} stroke-surface ${active === i ? "opacity-80" : ""}`}
            tabIndex={0}
            aria-label={`${s.label}: ${formatValue(s.value)} (${share(s.value)})`}
            onPointerEnter={() => setActive(i)}
            onPointerLeave={() => setActive(null)}
            onFocus={() => setActive(i)}
            onBlur={() => setActive(null)}
          />
        ))}
        <text x={cx} y={cy} textAnchor="middle" dy="0.32em" className="fill-ink text-body font-semibold">
          {formatValue(total)}
        </text>
      </svg>
      {hovered ? (
        <ChartTooltip
          x={cx + r * Math.sin(hovered.mid) * 0.8}
          y={cy - r * Math.cos(hovered.mid) * 0.8}
          width={width}
          heading={hovered.s.label}
          rows={[{ label: share(hovered.s.value), value: formatValue(hovered.s.value), index: hovered.i }]}
          shape="rect"
        />
      ) : null}
    </>
  );
}

export function PieChart({ slices, label }: { slices: Slice[]; label: string }) {
  const legend = <Legend items={slices.map((s, index) => ({ label: s.label, index }))} shape="rect" />;
  return <PlotBox legend={legend}>{(size) => <Donut slices={slices} label={label} {...size} />}</PlotBox>;
}
