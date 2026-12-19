"use client";

import { useSyncExternalStore } from "react";
import { cn } from "./cn";

function isApple(): boolean {
  return /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent);
}

const noop = () => () => undefined;

/** True on Apple platforms (Cmd); false on the server and elsewhere (Ctrl). */
export function useIsApple(): boolean {
  return useSyncExternalStore(noop, isApple, () => false);
}

const APPLE: Record<string, string> = { Mod: "⌘", Alt: "⌥", Shift: "⇧", Enter: "↵", Ctrl: "⌃" };
const OTHER: Record<string, string> = { Mod: "Ctrl", Enter: "Enter" };

type Props = {
  /** Keys of one shortcut; "Mod" is Cmd on Apple platforms and Ctrl elsewhere. */
  keys?: string[];
  children?: string;
  /** On a dark surface (tooltips, the ink tile). */
  inverted?: boolean;
  className?: string;
};

/** Keyboard key or shortcut hint, e.g. <Kbd keys={["Mod", "K"]} />. */
export function Kbd({ keys, children, inverted = false, className }: Props) {
  const apple = useIsApple();
  const map = apple ? APPLE : OTHER;
  const parts = keys ?? (children ? [children] : []);
  const label = parts.map((key) => (key === "Mod" ? (apple ? "Command" : "Control") : key)).join(" ");
  return (
    // A caller's `hidden sm:inline-flex` must win: cn() does not merge, so the default display is left out then.
    <kbd aria-label={label} className={cn(!/(^|\s)hidden(\s|$)/.test(className ?? "") && "inline-flex", "items-center gap-0.5", className)}>
      {parts.map((key, index) => (
        <span
          key={`${key}-${index}`}
          aria-hidden
          className={cn(
            "inline-flex h-[18px] min-w-[18px] items-center justify-center rounded border px-1 font-sans text-2xs leading-none font-medium",
            inverted ? "border-surface/30 text-surface" : "border-border bg-surface text-muted shadow-hairline",
          )}
        >
          {map[key] ?? key}
        </span>
      ))}
    </kbd>
  );
}
