import type { ComponentProps } from "react";
import { cn } from "./cn";
import { focusRingClass } from "./input";

type Props = ComponentProps<"textarea"> & { mono?: boolean };

export function Textarea({ className, mono = false, rows = 4, ...rest }: Props) {
  return (
    <textarea
      rows={rows}
      className={cn(
        "w-full rounded-md border border-border bg-surface px-2.5 py-1.5 text-body text-foreground shadow-xs transition-[border-color,box-shadow]",
        "placeholder:text-muted hover:border-muted/40 aria-[invalid=true]:border-destructive disabled:bg-background disabled:opacity-60",
        focusRingClass,
        mono && "font-mono text-xs leading-5",
        className,
      )}
      {...rest}
    />
  );
}
