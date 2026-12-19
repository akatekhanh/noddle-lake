import { cn } from "./cn";
import { normalizeStatus, STATUS, type CanonicalStatus } from "./status";

// Soft fills from the palette only: subtle for every state, a faint
// destructive wash for failures (as the error banner), and the live states
// keep the ember dot as their only colour (architecture.yaml ui.rules).
const PILL_TONE: Record<CanonicalStatus, string> = {
  succeeded: "bg-subtle ring-border/70",
  ready: "bg-subtle ring-border/70",
  running: "bg-surface ring-border",
  provisioning: "bg-surface ring-border",
  pending: "bg-subtle ring-border/70",
  failed: "bg-destructive/[0.06] ring-destructive/25",
  cancelled: "bg-subtle ring-border/70",
  unknown: "bg-subtle ring-border/70",
};

type Props = {
  /** Any raw backend state; mapped through the canonical vocabulary. */
  status: string | null | undefined;
  /** sm 20px for dense rows (default), md 24px for headers. */
  size?: "sm" | "md";
  /** Overrides the canonical label (keep it short). */
  label?: string;
  /**
   * Live states (running, provisioning) show the ember dot with a soft pulse
   * instead of a spinner; false keeps the dot still. Reduced motion stops it.
   */
  pulse?: boolean;
  /** outline: soft filled pill with a hairline ring (default); plain: icon and label only, for dense tables. */
  variant?: "outline" | "plain";
  /** Hover text with the raw state or a reason ("Failed: out of memory"). */
  title?: string;
};

export function StatusPill({ status, size = "sm", label, pulse = true, variant = "outline", title }: Props) {
  const canonical = normalizeStatus(status);
  const style = STATUS[canonical];
  return (
    <span
      data-status={canonical}
      title={title}
      className={cn(
        "inline-flex items-center font-medium whitespace-nowrap text-foreground",
        variant === "outline" && "rounded-full ring-1 ring-inset",
        variant === "outline" && PILL_TONE[canonical],
        variant === "outline" && (size === "sm" ? "h-5 gap-1 pr-2 pl-1.5 text-2xs" : "h-6 gap-1.5 pr-2.5 pl-2 text-xs"),
        variant === "plain" && (size === "sm" ? "gap-1 text-xs" : "gap-1.5 text-body"),
      )}
    >
      <StatusIcon status={canonical} size={size} pulse={pulse} />
      {label ?? style.label}
    </span>
  );
}

/** The status glyph alone (strips, trees, compact cells); pair it with a label or a title nearby. */
export function StatusIcon({ status, size = "sm", pulse = true }: { status: CanonicalStatus; size?: "sm" | "md"; pulse?: boolean }) {
  const style = STATUS[status];
  if (style.live) {
    // The Noddle ember dot marks running work (architecture.yaml ui.rules).
    return (
      <span aria-hidden data-glyph="live" className={cn("flex shrink-0 items-center justify-center", size === "sm" ? "size-3" : "size-3.5")}>
        <span className={cn("rounded-full bg-ember", size === "sm" ? "size-1.5" : "size-2", pulse && "motion-safe:animate-live")} />
      </span>
    );
  }
  const Icon = style.icon;
  return <Icon aria-hidden data-glyph={status} className={cn("shrink-0", size === "sm" ? "size-3" : "size-3.5", style.iconClass)} />;
}
