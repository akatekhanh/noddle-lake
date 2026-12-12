import { layers, type DagNode } from "../dag";

// Layered left-to-right layout of a task DAG: a task's column is its longest
// path from a root (dag.layers); within a column tasks are ordered by the
// mean row of their dependencies (one barycenter pass), which removes most
// edge crossings in workflow-sized graphs.

export const NODE_W = 188;
export const NODE_H = 54;
const GAP_X = 56;
const GAP_Y = 14;
const PAD = 12;

export type PlacedNode = { key: string; x: number; y: number };
export type PlacedEdge = { from: string; to: string; path: string };
export type DagLayout = { nodes: PlacedNode[]; edges: PlacedEdge[]; width: number; height: number };

function orderLayers(nodes: readonly DagNode[]): string[][] {
  const deps = new Map(nodes.map((n) => [n.key, n.depends_on ?? []]));
  const row = new Map<string, number>();
  return layers(nodes).map((layer, index) => {
    const ordered =
      index === 0
        ? layer
        : [...layer]
            .map((key, i) => {
              const rows = (deps.get(key) ?? []).map((d) => row.get(d)).filter((r): r is number => r !== undefined);
              const mean = rows.length > 0 ? rows.reduce((a, b) => a + b, 0) / rows.length : i;
              return { key, mean, i };
            })
            .sort((a, b) => a.mean - b.mean || a.i - b.i)
            .map((entry) => entry.key);
    ordered.forEach((key, i) => row.set(key, i));
    return ordered;
  });
}

function edgePath(from: PlacedNode, to: PlacedNode): string {
  const x1 = from.x + NODE_W;
  const y1 = from.y + NODE_H / 2;
  const x2 = to.x - 6;
  const y2 = to.y + NODE_H / 2;
  if (x2 <= x1) {
    // Back edge of a cyclic draft: loop below the nodes.
    const below = Math.max(from.y, to.y) + NODE_H + GAP_Y;
    return `M ${x1} ${y1} C ${x1 + 30} ${below}, ${x2 - 30} ${below}, ${x2} ${y2}`;
  }
  const mid = (x1 + x2) / 2;
  return `M ${x1} ${y1} C ${mid} ${y1}, ${mid} ${y2}, ${x2} ${y2}`;
}

export function layoutDag(nodes: readonly DagNode[]): DagLayout {
  const columns = orderLayers(nodes);
  const placed = new Map<string, PlacedNode>();
  columns.forEach((column, c) => {
    column.forEach((key, r) => placed.set(key, { key, x: PAD + c * (NODE_W + GAP_X), y: PAD + r * (NODE_H + GAP_Y) }));
  });
  const edges: PlacedEdge[] = [];
  for (const node of nodes) {
    const to = placed.get(node.key);
    for (const dep of node.depends_on ?? []) {
      const from = placed.get(dep);
      if (from && to && dep !== node.key) edges.push({ from: dep, to: node.key, path: edgePath(from, to) });
    }
  }
  const rows = Math.max(1, ...columns.map((c) => c.length));
  const backEdges = edges.some((e) => placed.get(e.from)!.x >= placed.get(e.to)!.x);
  return {
    nodes: [...placed.values()],
    edges,
    width: PAD * 2 + Math.max(1, columns.length) * (NODE_W + GAP_X) - GAP_X,
    // A back edge (cyclic draft) loops below the nodes; leave room for it.
    height: PAD * 2 + rows * (NODE_H + GAP_Y) - GAP_Y + (backEdges ? NODE_H : 0),
  };
}
