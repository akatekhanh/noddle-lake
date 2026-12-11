import type { ComponentProps } from "react";
import { cn } from "./cn";

type Props = ComponentProps<"textarea"> & { mono?: boolean };

export function Textarea({ className, mono = false, rows = 4, ...rest }: Props) {
  return (
    <textarea
      rows={rows}
      className={cn(
        "w-full rounded-md border border-parchment bg-background px-2.5 py-2 text-[13px] text-foreground",
        "placeholder:text-muted focus:border-ochre focus:outline-none aria-[invalid=true]:border-destructive",
        mono && "font-mono text-xs leading-5",
        className,
      )}
      {...rest}
    />
  );
}
