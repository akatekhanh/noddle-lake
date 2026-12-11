import type { KeyboardEvent } from "react";

// Roving focus over the visible tree items, in DOM order:
// Up/Down move, Home/End jump. Left/Right/Enter are handled by each item,
// which knows how to expand, collapse and navigate.
export function handleTreeKeys(event: KeyboardEvent<HTMLElement>): void {
  const keys = ["ArrowDown", "ArrowUp", "Home", "End"];
  if (!keys.includes(event.key)) return;
  const items = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('[role="treeitem"]'));
  if (items.length === 0) return;
  const index = items.indexOf(document.activeElement as HTMLElement);
  let next = index;
  if (event.key === "ArrowDown") next = Math.min(items.length - 1, index + 1);
  if (event.key === "ArrowUp") next = Math.max(0, index - 1);
  if (event.key === "Home") next = 0;
  if (event.key === "End") next = items.length - 1;
  event.preventDefault();
  items[next]?.focus();
}

/** The parent tree item of an item (for Left on a collapsed node). */
export function parentItem(item: HTMLElement): HTMLElement | null {
  const group = item.closest('[role="group"]');
  return group?.parentElement?.querySelector<HTMLElement>(':scope > [role="treeitem"]') ?? null;
}

/** The first child item of an expanded item (for Right on an open node). */
export function firstChildItem(item: HTMLElement): HTMLElement | null {
  return item.parentElement?.querySelector<HTMLElement>(':scope > [role="group"] [role="treeitem"]') ?? null;
}
