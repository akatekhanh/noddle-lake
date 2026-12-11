import { X } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "./cn";

type Props = {
  children: ReactNode;
  tone?: "neutral" | "accent" | "outline";
  /** Renders a remove button (e.g. revoke one privilege). */
  onRemove?: () => void;
  removeLabel?: string;
  mono?: boolean;
};

const TONES = {
  neutral: "bg-parchment text-foreground",
  accent: "bg-ochre/20 text-ink",
  outline: "border border-parchment text-foreground",
};

/** Small label: flags under a name, privileges, modes. */
export function Chip({ children, tone = "neutral", onRemove, removeLabel, mono = false }: Props) {
  return (
    <span
      className={cn(
        "inline-flex h-5 items-center gap-1 rounded px-1.5 text-[11px] leading-none font-medium whitespace-nowrap",
        mono && "font-mono",
        TONES[tone],
      )}
    >
      {children}
      {onRemove ? (
        <button
          type="button"
          onClick={onRemove}
          aria-label={removeLabel ?? "Remove"}
          className="-mr-0.5 rounded hover:bg-ink/10"
        >
          <X aria-hidden className="size-3 text-ink" />
        </button>
      ) : null}
    </span>
  );
}
