import { cn } from "./cn";

type Props = {
  /** Real measurements, oldest first (null breaks the line - never plotted as zero). */
  values: (number | null)[];
  /** Summary for screen readers, e.g. "Duration of the last 20 runs, 12 s to 3 m". */
  "aria-label": string;
  /** Hover text per point, same order as values (e.g. "Run 412 - 2 m 10 s"). */
  pointLabels?: string[];
  width?: number;
  height?: number;
  /** Soft area under the line. */
  area?: boolean;
  className?: string;
};

/**
 * Tiny single-series trend: a 1.5px accent line, the last point marked, no
 * axes. One series only - for comparisons use a real chart with a legend.
 */
export function Sparkline({ values, pointLabels, width = 96, height = 24, area = false, className, ...aria }: Props) {
  const numbers = values.filter((v): v is number => v !== null && Number.isFinite(v));
  if (numbers.length === 0) {
    return (
      <svg role="img" aria-label={aria["aria-label"]} width={width} height={height} className={cn("shrink-0", className)}>
        <line x1={0} x2={width} y1={height - 1} y2={height - 1} className="stroke-border" strokeWidth={1} />
      </svg>
    );
  }
  const min = Math.min(...numbers);
  const max = Math.max(...numbers);
  const pad = 2;
  const step = values.length > 1 ? (width - pad * 2) / (values.length - 1) : 0;
  const x = (i: number) => pad + i * step;
  const y = (v: number) => (max === min ? height / 2 : pad + (1 - (v - min) / (max - min)) * (height - pad * 2));

  // Segments between nulls.
  const segments: [number, number][][] = [];
  let current: [number, number][] = [];
  values.forEach((v, i) => {
    if (v === null || !Number.isFinite(v)) {
      if (current.length) segments.push(current);
      current = [];
    } else current.push([x(i), y(v)]);
  });
  if (current.length) segments.push(current);

  const lastIndex = values.findLastIndex((v) => v !== null && Number.isFinite(v));
  const last = values[lastIndex] as number;
  return (
    <svg role="img" aria-label={aria["aria-label"]} width={width} height={height} viewBox={`0 0 ${width} ${height}`} className={cn("shrink-0 overflow-visible", className)}>
      {area
        ? segments.map((points, i) =>
            points.length > 1 ? (
              <path
                key={`a${i}`}
                d={`M${points[0]![0]},${height} L${points.map((p) => p.join(",")).join(" L")} L${points[points.length - 1]![0]},${height} Z`}
                className="fill-accent-soft"
              />
            ) : null,
          )
        : null}
      {segments.map((points, i) => (
        <polyline
          key={i}
          points={points.map((p) => p.join(",")).join(" ")}
          fill="none"
          strokeWidth={1.5}
          strokeLinejoin="round"
          strokeLinecap="round"
          className="stroke-accent"
        />
      ))}
      <circle cx={x(lastIndex)} cy={y(last)} r={2.5} strokeWidth={1.5} className="fill-accent stroke-surface" />
      {pointLabels
        ? values.map((v, i) =>
            v === null ? null : (
              <rect key={`h${i}`} x={x(i) - Math.max(step, 4) / 2} y={0} width={Math.max(step, 4)} height={height} fill="transparent">
                <title>{pointLabels[i]}</title>
              </rect>
            ),
          )
        : null}
    </svg>
  );
}
