"use client";

import { Check, Copy } from "lucide-react";
import { useEffect, useRef, useState, type MouseEvent } from "react";
import { cn } from "./cn";
import { Tooltip } from "./tooltip";

type Props = {
  value: string;
  /** What is copied, for the accessible name and tooltip ("Copy table name"). */
  label?: string;
  size?: "xs" | "sm";
  className?: string;
};

async function writeClipboard(value: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(value);
    return true;
  } catch {
    return false;
  }
}

/** Icon button that copies an id, FQN or URL; the icon turns into a check for a moment. */
export function CopyButton({ value, label = "Copy", size = "xs", className }: Props) {
  const [state, setState] = useState<"idle" | "copied" | "failed">("idle");
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => () => void (timer.current && clearTimeout(timer.current)), []);

  const copy = async (event: MouseEvent) => {
    event.stopPropagation();
    const ok = await writeClipboard(value);
    setState(ok ? "copied" : "failed");
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setState("idle"), 1500);
  };

  const Icon = state === "copied" ? Check : Copy;
  const tip = state === "copied" ? "Copied" : state === "failed" ? "Could not copy" : label;
  return (
    <Tooltip content={tip}>
      <button
        type="button"
        aria-label={label}
        onClick={copy}
        className={cn(
          "inline-flex shrink-0 items-center justify-center rounded text-muted hover:bg-subtle hover:text-ink",
          size === "xs" ? "size-5" : "size-7",
          className,
        )}
      >
        <Icon aria-hidden className={size === "xs" ? "size-3" : "size-3.5"} />
        <span role="status" className="sr-only">
          {state === "copied" ? "Copied" : state === "failed" ? "Could not copy" : ""}
        </span>
      </button>
    </Tooltip>
  );
}
