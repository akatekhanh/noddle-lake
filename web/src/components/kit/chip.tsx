import { X, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "./cn";

type Props = {
  children: ReactNode;
  /** neutral: flags; outline: modes and types; accent: ink fill for emphasis; soft: accent-soft (selected, "you"). */
  tone?: "neutral" | "accent" | "outline" | "soft";
  /** Renders a remove button (e.g. revoke one privilege). */
  onRemove?: () => void;
  removeLabel?: string;
  mono?: boolean;
  icon?: LucideIcon;
  /** sm 18px (dense rows), md 20px (default). */
  size?: "sm" | "md";
  /** Hover text, e.g. the full value of a shortened label. */
  title?: string;
};

const TONES = {
  neutral: "bg-subtle text-foreground ring-1 ring-inset ring-border/60",
  accent: "bg-ink text-surface",
  outline: "border border-border bg-surface text-foreground",
  soft: "bg-accent-soft text-accent-strong ring-1 ring-inset ring-accent/15",
};

/** Small label: flags under a name, privileges, modes. */
export function Chip({ children, tone = "neutral", onRemove, removeLabel, mono = false, icon: Icon, size = "md", title }: Props) {
  return (
    <span
      title={title}
      className={cn(
        "inline-flex items-center gap-1 rounded-[5px] leading-none font-medium whitespace-nowrap",
        size === "sm" ? "h-[18px] px-1 text-[10.5px]" : "h-5 px-1.5 text-2xs",
        mono && "font-mono",
        TONES[tone],
      )}
    >
      {Icon ? <Icon aria-hidden className={cn("size-3 shrink-0", tone === "neutral" || tone === "outline" ? "text-muted" : undefined)} /> : null}
      {children}
      {onRemove ? (
        <button
          type="button"
          onClick={onRemove}
          aria-label={removeLabel ?? "Remove"}
          className={cn("-mr-0.5 rounded", tone === "accent" ? "hover:bg-surface/20" : "hover:bg-ink/10")}
        >
          <X aria-hidden className={cn("size-3", tone === "accent" ? "text-surface" : "text-ink")} />
        </button>
      ) : null}
    </span>
  );
}
