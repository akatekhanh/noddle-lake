"use client";

import { Copy } from "lucide-react";
import { Button, useToast } from "@/components/kit";
import type { ProfileOperator, StatementProfile } from "@/lib/api/endpoints/insights";
import { formatCount, formatDuration } from "@/lib/format";
import { formatBytes } from "../format";

type Node = { operator: ProfileOperator; depth: number };

/** Operators depth-first from the roots (parent_id null or unknown), children in id order. */
export function operatorTree(operators: ProfileOperator[]): Node[] {
  const ids = new Set(operators.map((o) => o.id));
  const children = new Map<number | null, ProfileOperator[]>();
  for (const op of [...operators].sort((a, b) => a.id - b.id)) {
    const parent = op.parent_id !== null && op.parent_id !== undefined && ids.has(op.parent_id) ? op.parent_id : null;
    children.set(parent, [...(children.get(parent) ?? []), op]);
  }
  const out: Node[] = [];
  const seen = new Set<number>();
  const walk = (parent: number | null, depth: number) => {
    for (const operator of children.get(parent) ?? []) {
      if (seen.has(operator.id)) continue;
      seen.add(operator.id);
      out.push({ operator, depth });
      walk(operator.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

const CELL = "border-b border-border px-2 py-1.5 text-right tabular-nums whitespace-nowrap";

function OperatorTable({ operators }: { operators: ProfileOperator[] }) {
  const nodes = operatorTree(operators);
  const total = Math.max(1, ...operators.map((o) => o.time_ms ?? 0));
  return (
    <div className="overflow-x-auto">
      <table aria-label="Operators" className="w-full border-separate border-spacing-0 text-xs">
        <thead>
          <tr className="text-muted">
            <th scope="col" className="border-b border-border px-2 py-1.5 text-left font-medium">
              Operator
            </th>
            <th scope="col" className={`${CELL} font-medium`}>
              Rows
            </th>
            <th scope="col" className={`${CELL} font-medium`}>
              Time
            </th>
            <th scope="col" className={`${CELL} hidden font-medium sm:table-cell`}>
              Memory
            </th>
            <th scope="col" className={`${CELL} font-medium`}>
              Spill
            </th>
          </tr>
        </thead>
        <tbody>
          {nodes.map(({ operator, depth }) => (
            <tr key={operator.id}>
              <th scope="row" className="border-b border-border px-2 py-1.5 text-left font-normal" style={{ paddingLeft: `${depth * 14 + 8}px` }}>
                <span className="font-mono text-ink">{operator.name}</span>
                <span aria-hidden className="mt-1 block h-1 rounded-full bg-subtle">
                  <span className="block h-1 rounded-full bg-accent" style={{ width: `${((operator.time_ms ?? 0) / total) * 100}%` }} />
                </span>
              </th>
              <td className={CELL}>{operator.rows === undefined ? "-" : formatCount(operator.rows)}</td>
              <td className={CELL}>{formatDuration(operator.time_ms)}</td>
              <td className={`${CELL} hidden sm:table-cell`}>{formatBytes(operator.memory_bytes)}</td>
              <td className={CELL}>{operator.spill_bytes ? formatBytes(operator.spill_bytes) : "-"}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Statement text and operator tree (rows, time, memory, spill) from the data plane. */
export function ProfileView({ profile }: { profile: StatementProfile }) {
  const { toast } = useToast();
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(profile.statement);
      toast({ title: "Statement copied." });
    } catch {
      toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" });
    }
  };
  const operators = profile.operators ?? [];
  return (
    <div className="flex flex-col gap-3">
      <div>
        <div className="mb-1 flex items-center justify-between gap-2">
          <h3 className="text-xs font-semibold text-ink">Statement</h3>
          <Button size="sm" variant="ghost" icon={Copy} onClick={() => void copy()}>
            Copy
          </Button>
        </div>
        <pre aria-label="Statement text" className="max-h-60 overflow-auto rounded-md border border-border bg-subtle px-3 py-2 font-mono text-xs whitespace-pre-wrap text-foreground">
          {profile.statement}
        </pre>
      </div>
      <div>
        <h3 className="mb-1 text-xs font-semibold text-ink">Operators</h3>
        {operators.length === 0 ? <p className="text-xs text-muted">The engine reported no operator profile.</p> : <OperatorTable operators={operators} />}
      </div>
    </div>
  );
}
