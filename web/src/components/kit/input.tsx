import type { ComponentProps } from "react";
import { cn } from "./cn";

export const controlClass =
  "h-8 w-full rounded-md border border-parchment bg-background px-2.5 text-[13px] text-foreground " +
  "placeholder:text-muted focus:border-ochre focus:outline-none aria-[invalid=true]:border-destructive " +
  "disabled:opacity-60";

export function Input({ className, ...rest }: ComponentProps<"input">) {
  return <input className={cn(controlClass, className)} {...rest} />;
}
