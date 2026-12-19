// The span waterfall of one trace as plain data: spans arranged as a tree
// by parent_span_id (a span whose parent is missing from the trace, or that
// sits in a parent cycle, is shown at the root), flattened depth first with
// children by start time, and each span's bar placed by
// (start - trace start) / trace length.

export type WaterfallInput = {
  span_id: string;
  parent_span_id?: string | null;
  name: string;
  start_time_us: number;
  end_time_us: number;
  status?: "UNSET" | "OK" | "ERROR";
};

export type WaterfallRow<S extends WaterfallInput = WaterfallInput> = {
  span: S;
  depth: number;
  /** Left edge of the bar, percent of the trace length. */
  offsetPct: number;
  /** Bar width, percent of the trace length (at least MIN_BAR_PCT so short spans stay visible). */
  widthPct: number;
  durationMs: number;
  /** Milliseconds from the trace start to the span start. */
  startMs: number;
  error: boolean;
  childCount: number;
};

export type Waterfall<S extends WaterfallInput = WaterfallInput> = {
  rows: WaterfallRow<S>[];
  /** Epoch microseconds of the earliest span start. */
  startUs: number;
  totalMs: number;
};

export const MIN_BAR_PCT = 0.5;

function byStart<S extends WaterfallInput>(a: S, b: S): number {
  return a.start_time_us - b.start_time_us || a.end_time_us - b.end_time_us || a.span_id.localeCompare(b.span_id);
}

/** Children per span id, and the roots: no parent, or a parent not in this trace. */
function index<S extends WaterfallInput>(spans: S[]): { roots: S[]; children: Map<string, S[]> } {
  const ids = new Set(spans.map((s) => s.span_id));
  const children = new Map<string, S[]>();
  const roots: S[] = [];
  for (const span of spans) {
    const parent = span.parent_span_id;
    if (!parent || parent === span.span_id || !ids.has(parent)) {
      roots.push(span);
      continue;
    }
    const list = children.get(parent) ?? [];
    list.push(span);
    children.set(parent, list);
  }
  roots.sort(byStart);
  for (const list of children.values()) list.sort(byStart);
  return { roots, children };
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function layoutWaterfall<S extends WaterfallInput>(input: readonly S[]): Waterfall<S> {
  // One row per span id (a span sent twice is shown once).
  const unique = [...new Map(input.map((s) => [s.span_id, s])).values()];
  if (unique.length === 0) return { rows: [], startUs: 0, totalMs: 0 };
  const startUs = Math.min(...unique.map((s) => s.start_time_us));
  const endUs = Math.max(...unique.map((s) => Math.max(s.end_time_us, s.start_time_us)));
  const totalUs = endUs - startUs;
  const { roots, children } = index(unique);
  const rows: WaterfallRow<S>[] = [];
  const placed = new Set<string>();

  const place = (span: S, depth: number) => {
    if (placed.has(span.span_id)) return;
    placed.add(span.span_id);
    const end = Math.max(span.end_time_us, span.start_time_us);
    const offsetPct = totalUs > 0 ? ((span.start_time_us - startUs) / totalUs) * 100 : 0;
    const rawWidth = totalUs > 0 ? ((end - span.start_time_us) / totalUs) * 100 : 100;
    const widthPct = clamp(rawWidth, MIN_BAR_PCT, 100);
    const kids = children.get(span.span_id) ?? [];
    rows.push({
      span,
      depth,
      offsetPct: clamp(offsetPct, 0, 100 - widthPct),
      widthPct,
      durationMs: (end - span.start_time_us) / 1000,
      startMs: (span.start_time_us - startUs) / 1000,
      error: span.status === "ERROR",
      childCount: kids.length,
    });
    for (const child of kids) place(child, depth + 1);
  };

  for (const root of roots) place(root, 0);
  // Spans in a parent cycle never hang off a root: show them at the root, by start time.
  for (const span of [...unique].sort(byStart)) place(span, 0);
  return { rows, startUs, totalMs: totalUs / 1000 };
}

/** Span durations, finer than formatDuration below a second: "0.42 ms", "8.5 ms", "120 ms", "1.25 s". */
export function formatSpanDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "-";
  if (ms < 1) return `${ms.toFixed(2)} ms`;
  if (ms < 10) return `${ms.toFixed(1)} ms`;
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(2)} s`;
  return `${(ms / 60_000).toFixed(1)} min`;
}

/** Attribute values as one line: strings as is, everything else as JSON. */
export function attributeText(value: unknown): string {
  if (typeof value === "string") return value;
  if (value === undefined) return "";
  return JSON.stringify(value);
}

/** Attributes sorted with the gen_ai.* and lake.* keys first, then the rest by name. */
export function sortedAttributes(attributes: Record<string, unknown> | undefined): [string, string][] {
  const rank = (key: string) => (key.startsWith("gen_ai.") ? 0 : key.startsWith("lake.") ? 1 : 2);
  return Object.entries(attributes ?? {})
    .sort(([a], [b]) => rank(a) - rank(b) || a.localeCompare(b))
    .map(([key, value]) => [key, attributeText(value)]);
}
