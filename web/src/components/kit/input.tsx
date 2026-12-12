import type { ComponentProps } from "react";
import { cn } from "./cn";

export const controlClass =
  "h-8 w-full rounded-md border border-border bg-surface px-2.5 text-[13px] text-foreground " +
  "placeholder:text-muted focus:border-accent focus:outline-none aria-[invalid=true]:border-destructive " +
  "disabled:opacity-60";

export function Input({ className, ...rest }: ComponentProps<"input">) {
  return <input className={cn(controlClass, className)} {...rest} />;
}
