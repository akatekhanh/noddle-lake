import { cn } from "./cn";

/** Placeholder block shown while data loads. */
export function Skeleton({ className }: { className?: string }) {
  return <span aria-hidden className={cn("block animate-pulse rounded bg-parchment", className)} />;
}
