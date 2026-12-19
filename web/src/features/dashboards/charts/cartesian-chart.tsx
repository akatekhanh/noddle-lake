"use client";

import { useId, useState, type KeyboardEvent, type PointerEvent } from "react";
import type { ChartData } from "../aggregate";
import { formatTick, formatValue, formatX, labelIndexes, linearScale, nearestIndex } from "../scale";
import { ChartTooltip, Legend, PlotBox } from "./chart-parts";
import { ChartDefs, fillProps, seriesStyle } from "./series-style";

// Line, area and bar charts in plain SVG (no chart library): one y axis,
// solid hairline gridlines, 2px lines, area washes at 10%, bars at most
// 24px wide with a 4px rounded data end and a square baseline, a 2px gap
// between neighbouring bars. Hover or arrow keys pick an x: a crosshair on
// line and area, the band on bars, and one tooltip lists every series.

export type CartesianKind = "line" | "area" | "bar";

type Props = { data: ChartData; kind: CartesianKind; label: string };

const PAD = { top: 8, right: 12, bottom: 22 };
const BAR_MAX = 24;
const BAR_GAP = 2;
const RADIUS = 4;

/** A bar from the baseline `y0` to `y1`, rounded at the data end only. */
export function barPath(x: number, w: number, y0: number, y1: number): string {
  const up = y1 <= y0;
  const h = Math.abs(y0 - y1);
  const r = Math.min(RADIUS, w / 2, h);
  if (h === 0) return "";
  if (up) {
    return `M${x},${y0} V${y1 + r} Q${x},${y1} ${x + r},${y1} H${x + w - r} Q${x + w},${y1} ${x + w},${y1 + r} V${y0} Z`;
  }
  return `M${x},${y0} V${y1 - r} Q${x},${y1} ${x + r},${y1} H${x + w - r} Q${x + w},${y1} ${x + w},${y1 - r} V${y0} Z`;
}

function linePath(points: ([number, number] | null)[]): string {
  let d = "";
  let pen = false;
  for (const p of points) {
    if (!p) {
      pen = false;
      continue;
    }
    d += `${pen ? "L" : "M"}${p[0]},${p[1]} `;
    pen = true;
  }
  return d.trim();
}

function Plot({ data, kind, label, width, height }: Props & { width: number; height: number }) {
  const uid = useId().replaceAll(":", "");
  const [active, setActive] = useState<number | null>(null);
  const values = data.series.flatMap((s) => s.values.filter((v): v is number => v !== null));
  const yProbe = linearScale(values, [0, 1], { zero: kind !== "line" });
  const tickWidth = Math.max(...yProbe.ticks.map((t) => formatTick(t, yProbe.domain[1]).length)) * 6.5 + 10;
  const left = Math.max(28, Math.round(tickWidth));
  const pw = Math.max(40, width - left - PAD.right);
  const ph = Math.max(40, height - PAD.top - PAD.bottom);
  const y = linearScale(values, [PAD.top + ph, PAD.top], { zero: kind !== "line" });
  const n = data.xs.length;
  const band = n > 0 ? pw / n : pw;
  const continuous = kind !== "bar" && data.xKind !== "category" && n > 1;
  const xNums = data.xs as number[];
  const xMin = continuous ? Math.min(...xNums) : 0;
  const xMax = continuous ? Math.max(...xNums) : 1;
  const xAt = (i: number) => (continuous ? left + ((xNums[i]! - xMin) / (xMax - xMin || 1)) * pw : left + band * i + band / 2);
  const positions = data.xs.map((_, i) => xAt(i));
  const k = Math.max(1, data.series.length);
  const barW = Math.max(2, Math.min(BAR_MAX, (band * 0.72 - BAR_GAP * (k - 1)) / k));
  const groupW = barW * k + BAR_GAP * (k - 1);
  const baseline = y(Math.max(y.domain[0], Math.min(0, y.domain[1])));
  const shown = labelIndexes(n, Math.max(2, Math.floor(pw / 84)));

  const pick = (event: PointerEvent<SVGRectElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const px = event.clientX - box.left + left;
    setActive(n > 0 ? nearestIndex(positions, px) : null);
  };
  const keys = (event: KeyboardEvent<SVGSVGElement>) => {
    if (n === 0) return;
    if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
      event.preventDefault();
      const step = event.key === "ArrowRight" ? 1 : -1;
      setActive((i) => (i === null ? (step > 0 ? 0 : n - 1) : Math.min(n - 1, Math.max(0, i + step))));
    } else if (event.key === "Escape") setActive(null);
  };

  const tooltipRows =
    active === null
      ? []
      : data.series.map((s, i) => ({ label: s.label, value: formatValue(s.values[active]), index: i }));
  return (
    <>
      <svg
        role="img"
        aria-label={`${label}: ${kind} chart, ${n} ${n === 1 ? "point" : "points"}${k > 1 ? `, ${k} series` : ""}. Use the arrow keys to read values.`}
        tabIndex={0}
        width={width}
        height={height}
        className="block overflow-visible outline-none focus-visible:ring-2 focus-visible:ring-accent/40"
        onKeyDown={keys}
        onBlur={() => setActive(null)}
      >
        <ChartDefs uid={uid} />
        {y.ticks.map((t) => (
          <g key={t}>
            <line x1={left} x2={left + pw} y1={y(t)} y2={y(t)} strokeWidth={1} className="stroke-border" />
            <text x={left - 6} y={y(t)} dy="0.32em" textAnchor="end" className="fill-muted text-[10px] tabular-nums">
              {formatTick(t, y.domain[1])}
            </text>
          </g>
        ))}
        {shown.map((i) => (
          <text key={i} x={positions[i]} y={PAD.top + ph + 15} textAnchor="middle" className="fill-muted text-[10px]">
            {formatX(data.xs[i]!, data.xKind).slice(0, 18)}
          </text>
        ))}
        {kind === "bar" && active !== null ? (
          <rect x={left + band * active} y={PAD.top} width={band} height={ph} className="fill-subtle" />
        ) : null}
        {kind === "bar"
          ? data.series.map((s, si) => (
              <g key={s.key} data-series={s.label}>
                {s.values.map((v, i) =>
                  v === null ? null : (
                    <path key={i} d={barPath(positions[i]! - groupW / 2 + si * (barW + BAR_GAP), barW, baseline, y(v))} {...fillProps(si, uid)} />
                  ),
                )}
              </g>
            ))
          : data.series.map((s, si) => {
              const style = seriesStyle(si);
              const points = s.values.map((v, i) => (v === null ? null : ([positions[i]!, y(v)] as [number, number])));
              const d = linePath(points);
              const solid = points.filter((p): p is [number, number] => p !== null);
              const area =
                kind === "area" && solid.length > 1
                  ? `${linePath(points)} L${solid[solid.length - 1]![0]},${baseline} L${solid[0]![0]},${baseline} Z`
                  : null;
              return (
                <g key={s.key} data-series={s.label}>
                  {area ? <path d={area} className={style.fill} fillOpacity={0.1} /> : null}
                  <path d={d} fill="none" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" strokeDasharray={style.dash} className={style.stroke} />
                  {solid.length === 1 ? <circle cx={solid[0]![0]} cy={solid[0]![1]} r={4} strokeWidth={2} className={`${style.fill} stroke-surface`} /> : null}
                </g>
              );
            })}
        <line x1={left} x2={left + pw} y1={baseline} y2={baseline} strokeWidth={1} className="stroke-muted/40" />
        {kind !== "bar" && active !== null ? (
          <g>
            <line x1={positions[active]} x2={positions[active]} y1={PAD.top} y2={PAD.top + ph} strokeWidth={1} className="stroke-muted" />
            {data.series.map((s, si) => {
              const v = s.values[active];
              return v === null || v === undefined ? null : (
                <circle key={s.key} cx={positions[active]} cy={y(v)} r={4} strokeWidth={2} className={`${seriesStyle(si).fill} stroke-surface`} />
              );
            })}
          </g>
        ) : null}
        <rect
          data-testid="chart-hit"
          x={left}
          y={PAD.top}
          width={pw}
          height={ph}
          fill="transparent"
          onPointerMove={pick}
          onPointerLeave={() => setActive(null)}
        />
      </svg>
      {active !== null ? (
        <ChartTooltip
          x={positions[active]!}
          y={PAD.top}
          width={width}
          heading={formatX(data.xs[active]!, data.xKind)}
          rows={tooltipRows}
          shape={kind === "bar" ? "rect" : "line"}
        />
      ) : null}
    </>
  );
}

export function CartesianChart({ data, kind, label }: Props) {
  const legend = <Legend items={data.series.map((s, index) => ({ label: s.label, index }))} shape={kind === "bar" ? "rect" : "line"} />;
  return <PlotBox legend={legend}>{(size) => <Plot data={data} kind={kind} label={label} {...size} />}</PlotBox>;
}
