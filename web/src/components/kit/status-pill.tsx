import { cn } from "./cn";
import { normalizeStatus, STATUS } from "./status";

type Props = {
  /** Any raw backend state; mapped through the canonical vocabulary. */
  status: string | null | undefined;
  size?: "sm" | "md";
  /** Overrides the canonical label (keep it short). */
  label?: string;
};

export function StatusPill({ status, size = "sm", label }: Props) {
  const canonical = normalizeStatus(status);
  const style = STATUS[canonical];
  const Icon = style.icon;
  return (
    <span
      data-status={canonical}
      className={cn(
        "inline-flex items-center gap-1 rounded-full border border-parchment bg-background font-medium whitespace-nowrap text-foreground",
        size === "sm" ? "h-5 px-1.5 text-[11px]" : "h-6 px-2 text-xs",
      )}
    >
      <Icon aria-hidden className={cn(size === "sm" ? "size-3" : "size-3.5", style.iconClass)} />
      {label ?? style.label}
    </span>
  );
}
