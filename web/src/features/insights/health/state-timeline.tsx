import { cn } from "@/components/kit";
import type { HealthTransition } from "@/lib/api/endpoints/insights";
import { formatTimeOfDay } from "./time";

// A compute's state over the health window as one horizontal band, in
// palette tokens only: running solid ink, starting/stopping light ink,
// stopped the subtle ground, error destructive. Colour never carries the
// state alone - every segment has a title and the key below names each
// fill, and the transitions are listed as text.

const FILL: Record<string, string> = {
  running: "bg-ink",
  starting: "bg-ink/35",
  stopping: "bg-ink/35",
  stopped: "bg-subtle",
  error: "bg-destructive",
};

const LABEL: Record<string, string> = { running: "Running", starting: "Starting", stopping: "Stopping", stopped: "Stopped", error: "Error" };

export type Segment = { state: string; from: number; to: number };

/** Segments of the window [from, to): the state in force at `from`, then each transition. */
export function segments(timeline: HealthTransition[], from: number, to: number): Segment[] {
  const sorted = [...timeline].sort((a, b) => a.at - b.at);
  const before = sorted.filter((t) => t.at <= from).at(-1);
  const inside = sorted.filter((t) => t.at > from && t.at < to);
  const starts = [{ at: from, state: before?.state ?? inside[0]?.state ?? "stopped" }, ...inside];
  return starts.map((s, i) => ({ state: s.state, from: s.at, to: starts[i + 1]?.at ?? to })).filter((s) => s.to > s.from);
}

type Props = { timeline: HealthTransition[]; from: number; to: number };

export function StateTimeline({ timeline, from, to }: Props) {
  const parts = segments(timeline, from, to);
  const span = Math.max(1, to - from);
  const present = [...new Set(parts.map((p) => p.state))];
  const recent = [...timeline].sort((a, b) => b.at - a.at).filter((t) => t.at >= from).slice(0, 5);
  return (
    <div className="flex flex-col gap-1.5">
      <div role="img" aria-label="State timeline" className="flex h-3 w-full gap-px overflow-hidden rounded-sm border border-border">
        {parts.map((part) => (
          <span
            key={part.from}
            title={`${LABEL[part.state] ?? part.state} ${formatTimeOfDay(part.from)} - ${formatTimeOfDay(part.to)}`}
            className={cn("h-full", FILL[part.state] ?? "bg-subtle")}
            style={{ width: `${((part.to - part.from) / span) * 100}%` }}
          />
        ))}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted">
        <span className="tabular-nums">{formatTimeOfDay(from)}</span>
        <ul aria-label="Timeline key" className="flex flex-wrap gap-3">
          {present.map((state) => (
            <li key={state} className="flex items-center gap-1">
              <span aria-hidden className={cn("inline-block size-2 rounded-sm border border-border", FILL[state] ?? "bg-subtle")} />
              {LABEL[state] ?? state}
            </li>
          ))}
        </ul>
        <span className="tabular-nums">now</span>
      </div>
      {recent.length > 0 ? (
        <ol aria-label="State changes" className="flex flex-col gap-0.5 text-xs text-foreground">
          {recent.map((t) => (
            <li key={`${t.at}-${t.state}`} className="flex gap-2">
              <span className="w-12 shrink-0 text-muted tabular-nums">{formatTimeOfDay(t.at)}</span>
              <span className="font-medium">{LABEL[t.state] ?? t.state}</span>
              {t.message ? <span className="min-w-0 break-words text-muted">{t.message}</span> : null}
            </li>
          ))}
        </ol>
      ) : null}
    </div>
  );
}
