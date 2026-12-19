"use client";

import { useCallback, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { cn } from "./cn";
import { usePersistentValue } from "./shell/use-persistent-value";

type Props = {
  /** horizontal: panes side by side (drag left/right); vertical: stacked (drag up/down). */
  direction?: "horizontal" | "vertical";
  /** First pane size in px (the second takes the rest). */
  defaultSize: number;
  minSize?: number;
  maxSize?: number;
  /** localStorage key; the size a user drags to is remembered. */
  storageKey?: string;
  /** Accessible name of the drag handle, e.g. "Resize catalog tree". */
  handleLabel?: string;
  first: ReactNode;
  second: ReactNode;
  className?: string;
};

const KEY_STEP = 16;

/** Two panes with a draggable, keyboard-resizable divider (arrow keys, Home/End). */
export function SplitPane({
  direction = "horizontal",
  defaultSize,
  minSize = 160,
  maxSize = 640,
  storageKey,
  handleLabel = "Resize panes",
  first,
  second,
  className,
}: Props) {
  const [stored, store] = usePersistentValue(storageKey ?? "");
  const [local, setLocal] = useState<number | null>(null);
  const saved = storageKey ? (stored ? Number(stored) : NaN) : (local ?? NaN);
  const size = Number.isFinite(saved) ? clamp(saved, minSize, maxSize) : defaultSize;
  const container = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  const horizontal = direction === "horizontal";

  const setSize = useCallback(
    (next: number) => {
      const value = clamp(Math.round(next), minSize, maxSize);
      if (storageKey) store(String(value));
      else setLocal(value);
    },
    [maxSize, minSize, storageKey, store],
  );

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    dragging.current = true;
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragging.current || !container.current) return;
    const box = container.current.getBoundingClientRect();
    setSize(horizontal ? event.clientX - box.left : event.clientY - box.top);
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    dragging.current = false;
    event.currentTarget.releasePointerCapture(event.pointerId);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const back = horizontal ? "ArrowLeft" : "ArrowUp";
    const forward = horizontal ? "ArrowRight" : "ArrowDown";
    if (event.key === back) setSize(size - KEY_STEP);
    else if (event.key === forward) setSize(size + KEY_STEP);
    else if (event.key === "Home") setSize(minSize);
    else if (event.key === "End") setSize(maxSize);
    else return;
    event.preventDefault();
  };

  return (
    <div
      ref={container}
      style={{ ["--split" as string]: `${size}px` }}
      className={cn("flex min-h-0 min-w-0", horizontal ? "flex-row" : "flex-col", className)}
    >
      <div className={cn("min-h-0 min-w-0 shrink-0 overflow-auto", horizontal ? "w-(--split)" : "h-(--split)")}>{first}</div>
      <div
        role="separator"
        tabIndex={0}
        aria-label={handleLabel}
        aria-orientation={horizontal ? "vertical" : "horizontal"}
        aria-valuenow={size}
        aria-valuemin={minSize}
        aria-valuemax={maxSize}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onKeyDown={onKeyDown}
        onDoubleClick={() => setSize(defaultSize)}
        className={cn(
          "group/handle relative z-10 shrink-0 touch-none bg-border select-none focus-visible:bg-accent focus-visible:outline-none",
          horizontal ? "w-px cursor-col-resize" : "h-px cursor-row-resize",
        )}
      >
        <span aria-hidden className={cn("absolute group-hover/handle:bg-accent/40", horizontal ? "inset-y-0 -left-1 w-2" : "inset-x-0 -top-1 h-2")} />
      </div>
      <div className="min-h-0 min-w-0 flex-1 overflow-auto">{second}</div>
    </div>
  );
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}
