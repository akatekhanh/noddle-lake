"use client";

import { useEffect, useState, type RefObject } from "react";

// Fixed-height row windowing for the results grid: only the rows in (and
// just around) the scroll box's viewport are rendered, with spacer rows
// above and below keeping the scroll height. Pure maths in `rowWindow` for
// tests; the hook only tracks scroll position and viewport height.

export type RowWindow = { start: number; end: number; padTop: number; padBottom: number };

/** Rows rendered when the viewport height is unknown (first paint, tests). */
export const FALLBACK_ROWS = 60;

export function rowWindow(count: number, rowHeight: number, scrollTop: number, viewport: number, overscan = 12): RowWindow {
  if (count === 0) return { start: 0, end: 0, padTop: 0, padBottom: 0 };
  const visible = viewport > 0 ? Math.ceil(viewport / rowHeight) : FALLBACK_ROWS;
  const first = Math.max(0, Math.floor(scrollTop / rowHeight));
  const start = Math.max(0, Math.min(first, count - 1) - overscan);
  const end = Math.min(count, first + visible + overscan);
  return { start, end, padTop: start * rowHeight, padBottom: (count - end) * rowHeight };
}

/** The window of `count` rows to render inside `scroller`, whose header row is `headerHeight` tall. */
export function useVirtualRows(scroller: RefObject<HTMLElement | null>, count: number, rowHeight: number, headerHeight: number) {
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(0);

  useEffect(() => {
    const element = scroller.current;
    if (!element) return;
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setScrollTop(element.scrollTop));
    };
    const measure = () => setViewport(Math.max(0, element.clientHeight - headerHeight));
    measure();
    element.addEventListener("scroll", onScroll, { passive: true });
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(element);
    return () => {
      cancelAnimationFrame(frame);
      element.removeEventListener("scroll", onScroll);
      observer?.disconnect();
    };
  }, [scroller, headerHeight]);

  return rowWindow(count, rowHeight, scrollTop, viewport);
}

/** The scrollTop that shows `row` with the least movement (keyboard moves). */
export function revealTop(row: number, rowHeight: number, scrollTop: number, viewport: number): number {
  const top = row * rowHeight;
  if (top < scrollTop) return top;
  if (top + rowHeight > scrollTop + viewport) return top + rowHeight - viewport;
  return scrollTop;
}
