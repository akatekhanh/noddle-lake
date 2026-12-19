import type { Position, Widget } from "./api";

// The page grid: 12 columns, rows of ROW_PX, positions as the contract
// bounds them (x 0-11, w 1-12, x + w <= 12, y 0-199, h 1-24). Moving and
// resizing snap to whole cells and are clamped, never rejected.

export const COLUMNS = 12;
export const MAX_ROW = 199;
export const MAX_HEIGHT = 24;
/** Height of one grid row in pixels. */
export const ROW_PX = 48;
export const GAP_PX = 12;

const clampTo = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, Math.round(v)));

export function clampPosition(p: Position): Position {
  const w = clampTo(p.w, 1, COLUMNS);
  const x = clampTo(p.x, 0, COLUMNS - w);
  const h = clampTo(p.h, 1, MAX_HEIGHT);
  const y = clampTo(p.y, 0, MAX_ROW);
  return { x, y, w, h };
}

export function moveBy(p: Position, dx: number, dy: number): Position {
  return clampPosition({ ...p, x: p.x + dx, y: p.y + dy });
}

export function resizeBy(p: Position, dw: number, dh: number): Position {
  const w = clampTo(p.w + dw, 1, COLUMNS - p.x);
  return clampPosition({ ...p, w, h: p.h + dh });
}

/** Whole cells a pointer moved, given one cell's size in pixels (gap included). */
export function cellsMoved(pixels: number, cellPx: number): number {
  return cellPx > 0 ? Math.round(pixels / cellPx) : 0;
}

/** A free spot for a new widget: the first row under every widget, at the left edge. */
export function placeNew(widgets: Pick<Widget, "position">[], size: { w: number; h: number }): Position {
  const bottom = widgets.reduce((max, w) => Math.max(max, w.position.y + w.position.h), 0);
  return clampPosition({ x: 0, y: bottom, ...size });
}

/** Whether two cells overlap. */
export function overlaps(a: Position, b: Position): boolean {
  return a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
}

/** The number of grid rows a page needs (at least one). */
export function rowsNeeded(widgets: Pick<Widget, "position">[]): number {
  return Math.max(1, ...widgets.map((w) => w.position.y + w.position.h));
}

/** CSS grid placement of a cell (1-based lines). */
export function gridArea(p: Position): string {
  return `${p.y + 1} / ${p.x + 1} / span ${p.h} / span ${p.w}`;
}
