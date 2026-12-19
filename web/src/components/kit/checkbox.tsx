"use client";

import { useEffect, useRef, type ComponentProps, type ReactNode } from "react";
import { cn } from "./cn";

type Props = Omit<ComponentProps<"input">, "type"> & {
  /** Visible label next to the box; without it pass an aria-label. */
  label?: ReactNode;
  /** Muted line under the label. */
  hint?: ReactNode;
  /** Mixed state (some children selected). */
  indeterminate?: boolean;
};

/** Native checkbox in the accent colour, with an optional label and hint. */
export function Checkbox({ label, hint, indeterminate = false, className, id, ...rest }: Props) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (ref.current) ref.current.indeterminate = indeterminate;
  }, [indeterminate]);
  const box = <input ref={ref} id={id} type="checkbox" className={cn("mt-[3px] size-3.5 shrink-0 cursor-pointer disabled:cursor-not-allowed", !label && className)} {...rest} />;
  if (!label) return box;
  return (
    <label htmlFor={id} className={cn("flex cursor-pointer items-start gap-2 text-body text-foreground has-[:disabled]:cursor-not-allowed has-[:disabled]:opacity-60", className)}>
      {box}
      <span className="min-w-0">
        {label}
        {hint ? <span className="block text-xs text-muted">{hint}</span> : null}
      </span>
    </label>
  );
}
