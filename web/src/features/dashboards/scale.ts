import type { XKind, XValue } from "./aggregate";

// Scales and tick labels of the SVG charts: clean round ticks (0 / 1,000 /
// 2,000 in full under 10,000, compact above), one style per axis.

/** A step of 1, 2 or 5 times a power of ten near `span / count`. */
export function niceStep(span: number, count: number): number {
  if (!(span > 0) || count < 1) return 1;
  const raw = span / count;
  const power = 10 ** Math.floor(Math.log10(raw));
  const fraction = raw / power;
  const nice = fraction <= 1 ? 1 : fraction <= 2 ? 2 : fraction <= 5 ? 5 : 10;
  return nice * power;
}

/** Round ticks covering [min, max]; the domain always includes 0 for bars and areas. */
export function niceTicks(min: number, max: number, count = 5): number[] {
  if (min === max) {
    if (min === 0) return [0, 1];
    const lo = Math.min(0, min);
    const hi = Math.max(0, max);
    return niceTicks(lo, hi, count);
  }
  const step = niceStep(max - min, count);
  const start = Math.floor(min / step) * step;
  const end = Math.ceil(max / step) * step;
  const ticks: number[] = [];
  for (let v = start; v <= end + step / 2; v += step) ticks.push(Number(v.toPrecision(12)));
  return ticks;
}

export type Linear = { (v: number): number; domain: [number, number]; ticks: number[] };

/** Maps the nice domain of `values` onto [from, to] (pixels; `from` is the bottom for a y axis). */
export function linearScale(values: number[], [from, to]: [number, number], { zero = true, count = 5 } = {}): Linear {
  const finite = values.filter(Number.isFinite);
  let min = finite.length ? Math.min(...finite) : 0;
  let max = finite.length ? Math.max(...finite) : 1;
  if (zero) {
    min = Math.min(0, min);
    max = Math.max(0, max);
  }
  const ticks = niceTicks(min, max, count);
  const lo = ticks[0]!;
  const hi = ticks[ticks.length - 1]!;
  const scale = ((v: number) => (hi === lo ? from : from + ((v - lo) / (hi - lo)) * (to - from))) as Linear;
  scale.domain = [lo, hi];
  scale.ticks = ticks;
  return scale;
}

const compact = new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: 1 });
const full = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 });

/** Axis tick label: in full under 10,000, compact once the axis reaches it. */
export function formatTick(v: number, axisMax: number): string {
  return Math.abs(axisMax) >= 10000 ? compact.format(v) : full.format(v);
}

/** A value in a tooltip, a table or a counter: in full, compact past a million. */
export function formatValue(v: number | null | undefined): string {
  if (v === null || v === undefined) return "-";
  return Math.abs(v) >= 1_000_000 ? compact.format(v) : full.format(v);
}

/** An x value as text: dates without a midnight time, numbers in full. */
export function formatX(x: XValue, kind: XKind): string {
  if (kind === "time" && typeof x === "number") {
    const iso = new Date(x).toISOString();
    return iso.endsWith("T00:00:00.000Z") ? iso.slice(0, 10) : iso.slice(0, 16).replace("T", " ");
  }
  if (kind === "number" && typeof x === "number") return full.format(x);
  return String(x);
}

/** At most `max` evenly spaced indexes of `n` labels (always the first and last). */
export function labelIndexes(n: number, max: number): number[] {
  if (n <= max) return Array.from({ length: n }, (_, i) => i);
  const step = Math.ceil((n - 1) / Math.max(1, max - 1));
  const out: number[] = [];
  for (let i = 0; i < n - 1; i += step) out.push(i);
  out.push(n - 1);
  return out;
}

/** The index of the x position nearest to `px` (crosshair snapping). */
export function nearestIndex(positions: number[], px: number): number {
  let best = 0;
  let bestDistance = Infinity;
  positions.forEach((p, i) => {
    const d = Math.abs(p - px);
    if (d < bestDistance) {
      best = i;
      bestDistance = d;
    }
  });
  return best;
}
