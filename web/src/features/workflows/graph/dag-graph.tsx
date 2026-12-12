"use client";

import { CircleDashed } from "lucide-react";
import { useId, useMemo } from "react";
import { cn, normalizeStatus, STATUS } from "@/components/kit";
import type { WorkflowRunState } from "@/lib/api/endpoints/workflows";
import type { DagNode } from "../dag";
import { stateLabel, statusProps } from "../model";
import { layoutDag, NODE_H, NODE_W } from "./layout";

export type GraphTask = DagNode & { run_if?: string | null };

/** What one node shows: a second line, and optionally a run state. */
export type NodeInfo = { subtitle: string; state?: WorkflowRunState; note?: string };

type Props = {
  "aria-label": string;
  tasks: readonly GraphTask[];
  describe: (key: string) => NodeInfo;
  selected?: string | null;
  onSelect?: (key: string) => void;
  /** Tasks drawn in ink (e.g. what a repair re-runs); the rest fade. */
  highlighted?: ReadonlySet<string> | null;
};

function StateIcon({ state }: { state?: WorkflowRunState }) {
  if (!state) return <CircleDashed aria-hidden className="size-3.5 shrink-0 text-muted" />;
  const style = STATUS[normalizeStatus(statusProps(state).status)];
  const Icon = style.icon;
  return <Icon aria-hidden className={cn("size-3.5 shrink-0", style.iconClass)} />;
}

/**
 * The task DAG, left to right, drawn with SVG edges under positioned nodes.
 * State reads from the icon and label first; only failure is red
 * (architecture.yaml ui.rules). Edges into a task with a run_if other than
 * all_succeeded are dashed.
 */
export function DagGraph({ tasks, describe, selected, onSelect, highlighted, ...aria }: Props) {
  const markerId = useId().replaceAll(":", "");
  const layout = useMemo(() => layoutDag(tasks), [tasks]);
  const runIf = new Map(tasks.map((t) => [t.key, t.run_if ?? "all_succeeded"]));

  return (
    <div className="overflow-x-auto rounded-md border border-border bg-background">
      <div role="group" aria-label={aria["aria-label"]} className="relative" style={{ width: layout.width, height: layout.height }}>
        <svg aria-hidden className="absolute inset-0" width={layout.width} height={layout.height}>
          <defs>
            <marker id={markerId} viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M 0 0 L 8 4 L 0 8 z" className="fill-muted" />
            </marker>
          </defs>
          {layout.edges.map((edge) => {
            const lit = !highlighted || (highlighted.has(edge.from) && highlighted.has(edge.to));
            return (
              <path
                key={`${edge.from}->${edge.to}`}
                d={edge.path}
                fill="none"
                strokeWidth={1.25}
                strokeDasharray={runIf.get(edge.to) !== "all_succeeded" ? "4 3" : undefined}
                markerEnd={`url(#${markerId})`}
                className={lit ? "stroke-muted" : "stroke-border"}
              />
            );
          })}
        </svg>
        {layout.nodes.map((node) => {
          const info = describe(node.key);
          const dim = highlighted ? !highlighted.has(node.key) : false;
          const label = [node.key, info.subtitle, info.state ? stateLabel(info.state) : null, info.note].filter(Boolean).join(", ");
          const className = cn(
            "absolute flex flex-col justify-center gap-0.5 rounded-md border bg-surface px-2.5 text-left",
            info.state === "failed" ? "border-destructive" : info.state === "running" ? "border-ink" : "border-border",
            selected === node.key && "ring-2 ring-accent ring-offset-1 ring-offset-background",
            dim && "opacity-45",
            onSelect && "hover:bg-subtle focus:outline-none focus-visible:ring-2 focus-visible:ring-accent",
          );
          const body = (
            <>
              <span className="flex min-w-0 items-center gap-1.5">
                <StateIcon state={info.state} />
                <span className="truncate font-mono text-xs font-medium text-ink">{node.key}</span>
              </span>
              <span className="truncate pl-5 text-[11px] text-muted">
                {info.subtitle}
                {info.note ? ` · ${info.note}` : ""}
              </span>
            </>
          );
          const style = { left: node.x, top: node.y, width: NODE_W, height: NODE_H };
          return onSelect ? (
            <button key={node.key} type="button" aria-label={label} aria-pressed={selected === node.key} className={className} style={style} onClick={() => onSelect(node.key)}>
              {body}
            </button>
          ) : (
            <div key={node.key} role="img" aria-label={label} className={className} style={style}>
              {body}
            </div>
          );
        })}
      </div>
    </div>
  );
}
