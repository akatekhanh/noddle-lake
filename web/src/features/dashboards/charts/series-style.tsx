import { cn } from "@/components/kit";

// Series identity (P-UI-01): six categorical slots from ui.palette chart-1..6
// (validated for colour-blind separation), then a seventh "Other" slot in
// muted with a dotted line and a hatch fill. Past six named series, the tail
// folds into "Other" (aggregate.ts). Hue is never the only channel: a legend
// names every series and each chart has a table view.

export type SeriesStyle = {
  /** Tailwind classes of a stroke (lines, legend keys). */
  stroke: string;
  /** Tailwind classes of a solid fill (bars, slices, markers). */
  fill: string;
  /** SVG stroke-dasharray of a line, if any. */
  dash?: string;
  /** Use the hatch pattern for fills (id from <ChartDefs/>). */
  hatch?: boolean;
};

export const SERIES_STYLES: SeriesStyle[] = [
  { stroke: "stroke-chart-1", fill: "fill-chart-1" },
  { stroke: "stroke-chart-2", fill: "fill-chart-2" },
  { stroke: "stroke-chart-3", fill: "fill-chart-3" },
  { stroke: "stroke-chart-4", fill: "fill-chart-4" },
  { stroke: "stroke-chart-5", fill: "fill-chart-5" },
  { stroke: "stroke-chart-6", fill: "fill-chart-6" },
  { stroke: "stroke-muted", fill: "fill-muted", dash: "2 3", hatch: true },
];

export function seriesStyle(index: number): SeriesStyle {
  return SERIES_STYLES[Math.min(index, SERIES_STYLES.length - 1)]!;
}

export const HATCH_ID = "dash-hatch";

/** Pattern definitions a chart's fills may reference. */
export function ChartDefs({ uid }: { uid: string }) {
  return (
    <defs>
      <pattern id={`${HATCH_ID}-${uid}`} patternUnits="userSpaceOnUse" width={6} height={6} patternTransform="rotate(45)">
        <rect width={6} height={6} className="fill-border" />
        <line x1={0} y1={0} x2={0} y2={6} strokeWidth={3} className="stroke-muted" />
      </pattern>
    </defs>
  );
}

/** Props of a filled mark (bar, slice) in slot `index`. */
export function fillProps(index: number, uid: string): { className: string; fill?: string } {
  const s = seriesStyle(index);
  return s.hatch ? { className: "", fill: `url(#${HATCH_ID}-${uid})` } : { className: s.fill };
}

/** A legend or tooltip key that mirrors the mark: a short line for lines, a swatch for fills. */
export function SeriesKey({ index, shape }: { index: number; shape: "line" | "rect" }) {
  const s = seriesStyle(index);
  if (shape === "line") {
    return (
      <svg aria-hidden width={14} height={8} className="shrink-0">
        <line x1={0} x2={14} y1={4} y2={4} strokeWidth={2} strokeDasharray={s.dash} strokeLinecap="round" className={s.stroke} />
      </svg>
    );
  }
  return (
    <svg aria-hidden width={10} height={10} className="shrink-0">
      {s.hatch ? (
        <>
          <rect width={10} height={10} rx={2} className="fill-border" />
          <path d="M0 10 L10 0 M-2 4 L4 -2 M6 12 L12 6" strokeWidth={2} className="stroke-muted" />
        </>
      ) : (
        <rect width={10} height={10} rx={2} className={cn(s.fill)} />
      )}
    </svg>
  );
}
