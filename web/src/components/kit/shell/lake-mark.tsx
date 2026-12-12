import { cn } from "../cn";

/**
 * The Noddle Lake product mark (architecture.yaml ui.rules): a tile square,
 * a surface glyph (a layer line over two calm waves - a lakehouse) and the
 * Noddle family ember dot in the top-right corner. Same drawing as
 * src/app/icon.svg; size it with a `size-*` class.
 */
export function LakeMark({ className }: { className?: string }) {
  return (
    <svg aria-hidden viewBox="0 0 32 32" className={cn("shrink-0", className)}>
      <rect width="32" height="32" rx="9" className="fill-tile" />
      <g fill="none" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" className="stroke-surface">
        <path d="M8.5 9H16" />
        <path d="M7 15.5c3-2.8 6-2.8 9 0s6 2.8 9 0" />
        <path d="M7 22c3-2.8 6-2.8 9 0s6 2.8 9 0" />
      </g>
      <circle cx="24" cy="8" r="3.6" strokeWidth="1.6" className="fill-ember stroke-tile" />
    </svg>
  );
}
