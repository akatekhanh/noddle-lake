"use client";

import { useEffect, useRef } from "react";

function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName) || target.closest("[role=dialog]") !== null;
}

/**
 * List-page keys: `/` focuses the page's search box (the first search
 * input in main), `n` runs onNew when given. Ignored while typing, inside a
 * dialog, or with a modifier held.
 */
export function useListShortcuts({ onNew }: { onNew?: (() => void) | null } = {}) {
  const latest = useRef(onNew);
  useEffect(() => {
    latest.current = onNew;
  });
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || typing(event.target)) return;
      if (event.key === "/") {
        const search = document.querySelector<HTMLInputElement>('main input[type="search"], input[type="search"]');
        if (search) {
          event.preventDefault();
          search.focus();
          search.select();
        }
      } else if ((event.key === "n" || event.key === "N") && latest.current) {
        event.preventDefault();
        latest.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
