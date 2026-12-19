"use client";

import { GripVertical, MoveDiagonal2, Pencil, Trash2 } from "lucide-react";
import { useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { Button } from "@/components/kit";
import { WidgetCard } from "../charts/widget-view";
import type { Page, Position, Widget } from "../api";
import { cellsMoved, COLUMNS, GAP_PX, moveBy, resizeBy, ROW_PX } from "../grid";
import { widgetTitle } from "../model";
import { CELL_CLASS, cellStyle, GRID_CLASS, gridStyle, useWidgetState, type GridSource } from "../viewer/dashboard-grid";

// The page grid in edit mode: each widget has a move handle (drag, or the
// arrow keys) and a resize handle (drag, or Shift + arrow keys), both
// snapping to whole cells; positions are clamped to the 12-column grid.

type Drag = { id: string; mode: "move" | "resize"; startX: number; startY: number; from: Position };

type Props = {
  source: GridSource;
  page: Page;
  onMove: (id: string, p: Position) => void;
  onEdit: (w: Widget) => void;
  onRemove: (w: Widget) => void;
};

function EditCell({ source, widget, preview, handles }: { source: GridSource; widget: Widget; preview: Position; handles: (w: Widget) => ReactNode }) {
  const state = useWidgetState(source, widget);
  return (
    <div className={CELL_CLASS} style={cellStyle({ ...widget, position: preview })} data-widget={widget.id}>
      <WidgetCard widget={widget} state={state} actions={handles(widget)} />
    </div>
  );
}

export function EditGrid({ source, page, onMove, onEdit, onRemove }: Props) {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [preview, setPreview] = useState<Position | null>(null);

  const cellPx = () => {
    const width = gridRef.current?.getBoundingClientRect().width ?? 0;
    return { x: width > 0 ? (width + GAP_PX) / COLUMNS : 80, y: ROW_PX + GAP_PX };
  };
  const start = (w: Widget, mode: Drag["mode"]) => (e: PointerEvent<HTMLButtonElement>) => {
    e.currentTarget.setPointerCapture?.(e.pointerId);
    setDrag({ id: w.id, mode, startX: e.clientX, startY: e.clientY, from: w.position });
    setPreview(w.position);
  };
  const move = (e: PointerEvent<HTMLButtonElement>) => {
    if (!drag) return;
    const size = cellPx();
    const dx = cellsMoved(e.clientX - drag.startX, size.x);
    const dy = cellsMoved(e.clientY - drag.startY, size.y);
    setPreview(drag.mode === "move" ? moveBy(drag.from, dx, dy) : resizeBy(drag.from, dx, dy));
  };
  const end = () => {
    if (drag && preview && (preview.x !== drag.from.x || preview.y !== drag.from.y || preview.w !== drag.from.w || preview.h !== drag.from.h)) {
      onMove(drag.id, preview);
    }
    setDrag(null);
    setPreview(null);
  };
  const keys = (w: Widget, mode: Drag["mode"]) => (e: KeyboardEvent<HTMLButtonElement>) => {
    const delta: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    const d = delta[e.key];
    if (!d) return;
    e.preventDefault();
    const resize = mode === "resize" || e.shiftKey;
    onMove(w.id, resize ? resizeBy(w.position, d[0], d[1]) : moveBy(w.position, d[0], d[1]));
  };

  const handles = (w: Widget) => {
    const title = widgetTitle(w);
    const p = w.position;
    return (
      <>
        <Button size="xs" variant="ghost" iconOnly icon={Pencil} aria-label={`Edit ${title}`} onClick={() => onEdit(w)} />
        <Button size="xs" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove ${title}`} onClick={() => onRemove(w)} />
        <button
          type="button"
          aria-label={`Move ${title}, column ${p.x + 1}, row ${p.y + 1}. Arrow keys move; Shift and arrow keys resize.`}
          className="inline-flex size-6 cursor-grab touch-none items-center justify-center rounded text-muted hover:bg-subtle hover:text-ink active:cursor-grabbing"
          onPointerDown={start(w, "move")}
          onPointerMove={move}
          onPointerUp={end}
          onPointerCancel={end}
          onKeyDown={keys(w, "move")}
        >
          <GripVertical aria-hidden className="size-3.5" />
        </button>
        <button
          type="button"
          aria-label={`Resize ${title}, ${p.w} columns by ${p.h} rows. Arrow keys resize.`}
          className="inline-flex size-6 cursor-nwse-resize touch-none items-center justify-center rounded text-muted hover:bg-subtle hover:text-ink"
          onPointerDown={start(w, "resize")}
          onPointerMove={move}
          onPointerUp={end}
          onPointerCancel={end}
          onKeyDown={keys(w, "resize")}
        >
          <MoveDiagonal2 aria-hidden className="size-3.5" />
        </button>
      </>
    );
  };

  const widgets = page.widgets.map((w) => (drag?.id === w.id && preview ? { ...w, position: preview } : w));
  return (
    <div ref={gridRef} className={GRID_CLASS} style={gridStyle(widgets)} data-testid="edit-grid">
      {page.widgets.map((w) => (
        <EditCell key={w.id} source={source} widget={w} preview={drag?.id === w.id && preview ? preview : w.position} handles={handles} />
      ))}
    </div>
  );
}
