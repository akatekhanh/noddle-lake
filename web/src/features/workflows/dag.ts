// Pure DAG helpers for workflow tasks (business-spec workflows rules): the
// editor validates with them, the graph lays tasks out in layers, and repair
// computes which tasks re-run. The server checks the same rules again.

export type DagNode = { key: string; depends_on?: string[] | null };

export type DagIssue =
  | { kind: "duplicate_key"; key: string }
  | { kind: "self_dependency"; key: string }
  | { kind: "unknown_dependency"; key: string; dependency: string }
  | { kind: "cycle"; path: string[] };

function depsOf(node: DagNode): string[] {
  return node.depends_on ?? [];
}

/**
 * The first dependency cycle found, as a closed path (`[a, b, a]` means a
 * depends on b and b on a), or null for a DAG. Unknown dependencies are
 * ignored here; dagIssues reports them.
 */
export function findCycle(nodes: readonly DagNode[]): string[] | null {
  const byKey = new Map(nodes.map((n) => [n.key, n]));
  const state = new Map<string, "visiting" | "done">();
  const stack: string[] = [];

  const visit = (key: string): string[] | null => {
    const mark = state.get(key);
    if (mark === "done") return null;
    if (mark === "visiting") return [...stack.slice(stack.indexOf(key)), key];
    state.set(key, "visiting");
    stack.push(key);
    for (const dep of depsOf(byKey.get(key)!)) {
      if (!byKey.has(dep)) continue;
      const cycle = visit(dep);
      if (cycle) return cycle;
    }
    stack.pop();
    state.set(key, "done");
    return null;
  };

  for (const node of nodes) {
    const cycle = visit(node.key);
    if (cycle) return cycle;
  }
  return null;
}

/** Every structural problem of the task graph, in a stable order. */
export function dagIssues(nodes: readonly DagNode[]): DagIssue[] {
  const issues: DagIssue[] = [];
  const seen = new Set<string>();
  for (const node of nodes) {
    if (seen.has(node.key)) issues.push({ kind: "duplicate_key", key: node.key });
    seen.add(node.key);
  }
  for (const node of nodes) {
    for (const dep of depsOf(node)) {
      if (dep === node.key) issues.push({ kind: "self_dependency", key: node.key });
      else if (!seen.has(dep)) issues.push({ kind: "unknown_dependency", key: node.key, dependency: dep });
    }
  }
  const withoutSelf = nodes.map((n) => ({ key: n.key, depends_on: depsOf(n).filter((d) => d !== n.key) }));
  const cycle = findCycle(withoutSelf);
  if (cycle) issues.push({ kind: "cycle", path: cycle });
  return issues;
}

/** One sentence per issue, for inline errors. */
export function describeIssue(issue: DagIssue): string {
  switch (issue.kind) {
    case "duplicate_key":
      return `Two tasks share the key ${issue.key}.`;
    case "self_dependency":
      return `Task ${issue.key} depends on itself.`;
    case "unknown_dependency":
      return `Task ${issue.key} depends on ${issue.dependency}, which is not a task of this workflow.`;
    case "cycle":
      return `These tasks depend on each other in a cycle: ${issue.path.join(" -> ")}.`;
  }
}

/**
 * Tasks in layers by longest path from a root: a task sits one layer right of
 * its deepest dependency. Tasks caught in a cycle go into a final layer so a
 * broken draft still renders.
 */
export function layers(nodes: readonly DagNode[]): string[][] {
  const byKey = new Map(nodes.map((n) => [n.key, n]));
  const depth = new Map<string, number>();
  const resolving = new Set<string>();
  let cyclic = false;

  const depthOf = (key: string): number => {
    const known = depth.get(key);
    if (known !== undefined) return known;
    if (resolving.has(key)) {
      cyclic = true;
      return 0;
    }
    resolving.add(key);
    const deps = depsOf(byKey.get(key)!).filter((d) => byKey.has(d) && d !== key);
    const value = deps.length === 0 ? 0 : Math.max(...deps.map(depthOf)) + 1;
    resolving.delete(key);
    depth.set(key, value);
    return value;
  };

  for (const node of nodes) depthOf(node.key);
  const inCycle = cyclic ? new Set(findCycle(nodes) ?? []) : new Set<string>();
  const result: string[][] = [];
  for (const node of nodes) {
    if (inCycle.has(node.key)) continue;
    const d = depth.get(node.key) ?? 0;
    (result[d] ??= []).push(node.key);
  }
  const dense = result.filter((layer) => layer && layer.length > 0);
  if (inCycle.size > 0) dense.push(nodes.filter((n) => inCycle.has(n.key)).map((n) => n.key));
  return dense;
}

/** Task keys in dependency order (layer by layer, definition order within a layer). */
export function topologicalOrder(nodes: readonly DagNode[]): string[] {
  return layers(nodes).flat();
}

/** `keys` plus every task downstream of them (transitively depending on one). */
export function downstreamOf(nodes: readonly DagNode[], keys: Iterable<string>): Set<string> {
  const dependents = new Map<string, string[]>();
  for (const node of nodes) {
    for (const dep of depsOf(node)) dependents.set(dep, [...(dependents.get(dep) ?? []), node.key]);
  }
  const result = new Set<string>();
  const queue = [...keys];
  while (queue.length > 0) {
    const key = queue.shift()!;
    if (result.has(key)) continue;
    result.add(key);
    queue.push(...(dependents.get(key) ?? []));
  }
  return result;
}

/** The plan a repair shows before it runs: what was picked and what re-runs because of it. */
export type RepairPlan = { selected: string[]; downstream: string[]; rerun: string[] };

/**
 * What repairing a run re-runs: the selected tasks and everything downstream
 * of them, in dependency order (business-spec: "re-runs its failed and
 * cancelled tasks and everything downstream of them").
 */
export function repairPlan(nodes: readonly DagNode[], selected: Iterable<string>): RepairPlan {
  const picked = new Set(selected);
  const all = downstreamOf(nodes, picked);
  const order = topologicalOrder(nodes);
  const rerun = order.filter((key) => all.has(key));
  return {
    selected: order.filter((key) => picked.has(key)),
    downstream: rerun.filter((key) => !picked.has(key)),
    rerun,
  };
}

/** Tasks a repair picks by default: the failed and cancelled ones. */
export function defaultRepairSelection(taskRuns: readonly { task_key: string; state: string }[]): string[] {
  return taskRuns.filter((t) => t.state === "failed" || t.state === "cancelled").map((t) => t.task_key);
}
