"use client";

import type { ReactElement, ReactNode } from "react";
import { Tooltip } from "@/components/kit";

type Props = {
  /** Tooltip text; nothing renders around the child when it is empty. */
  label: ReactNode;
  /** One element that can hold a ref (a span, a button...). */
  children: ReactElement;
  side?: "top" | "bottom" | "left" | "right";
  mono?: boolean;
};

/** Tooltip for non-button triggers (times, truncated ids), on top of the kit Tooltip. */
export function Hint({ label, children, side = "top", mono = false }: Props) {
  return (
    <Tooltip side={side} content={mono && label ? <span className="font-mono">{label}</span> : label}>
      {children}
    </Tooltip>
  );
}
