"use client";

import { useRef, type KeyboardEvent, type PointerEvent } from "react";
import { cn } from "@/components/kit";
import type { QueryColumn } from "@/lib/gateway/run-query";
import { TypeIcon } from "./type-icon";

type Props = {
  column: QueryColumn;
  width: number;
  numeric: boolean;
  selected: boolean;
  onSelect: () => void;
  onResize: (width: number) => void;
  onReset: () => void;
};

const KEY_STEP = 16;

/**
 * One column header of the results grid: type icon (tooltip names the
 * type), name and engine type; a click selects the column. The handle on
 * its right edge resizes it by drag or arrow keys; a double click or Enter
 * on the handle goes back to the automatic width.
 */
export function GridHeaderCell({ column, width, numeric, selected, onSelect, onResize, onReset }: Props) {
  const drag = useRef<{ x: number; width: number } | null>(null);

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    event.preventDefault();
    event.stopPropagation();
    drag.current = { x: event.clientX, width };
    event.currentTarget.setPointerCapture?.(event.pointerId);
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (drag.current) onResize(drag.current.width + event.clientX - drag.current.x);
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    drag.current = null;
    event.currentTarget.releasePointerCapture?.(event.pointerId);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // The grid around uses arrows to move the selection; the handle keeps its own.
    event.stopPropagation();
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      onResize(width + (event.key === "ArrowRight" ? KEY_STEP : -KEY_STEP));
    } else if (event.key === "Enter") {
      event.preventDefault();
      onReset();
    }
  };

  return (
    <th
      scope="col"
      data-selected={selected || undefined}
      className={cn(
        "sticky top-0 z-10 h-8 border-r border-b border-border p-0 text-xs font-normal",
        selected ? "bg-accent-soft" : "bg-surface",
      )}
    >
      <div className="relative flex h-8 items-center">
        <button
          type="button"
          onClick={onSelect}
          aria-label={`${column.name} (${column.type}), select column`}
          title={`${column.name} (${column.type}). Click to select the column.`}
          className={cn("flex h-full min-w-0 flex-1 items-center gap-1.5 px-2.5 hover:bg-subtle", numeric && "flex-row-reverse text-right")}
        >
          <TypeIcon type={column.type} />
          <span className={cn("flex min-w-0 items-baseline gap-1.5", numeric && "flex-row-reverse")}>
            <span className="truncate font-semibold text-ink">{column.name}</span>
            <span className="hidden truncate font-mono text-[10px] text-muted sm:inline">{column.type}</span>
          </span>
        </button>
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label={`Resize column ${column.name}`}
          aria-valuenow={width}
          tabIndex={0}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onDoubleClick={onReset}
          onKeyDown={onKeyDown}
          className="absolute top-0 -right-1 z-10 h-full w-2 cursor-col-resize touch-none after:absolute after:inset-y-1.5 after:left-[3px] after:w-0.5 after:rounded hover:after:bg-accent focus-visible:outline-none focus-visible:after:bg-accent"
        />
      </div>
    </th>
  );
}
