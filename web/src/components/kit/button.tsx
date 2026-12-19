import { Loader2, type LucideIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { cn } from "./cn";
import { Tooltip } from "./tooltip";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "destructive";
export type ButtonSize = "xs" | "sm" | "md" | "lg";

// Icons in secondary and ghost buttons are muted and darken on hover; filled buttons keep the text colour.
const VARIANTS: Record<ButtonVariant, string> = {
  primary: "bg-accent text-surface shadow-xs hover:bg-accent-strong active:bg-accent-strong",
  secondary:
    "border border-border bg-surface text-foreground shadow-xs hover:border-muted/40 hover:bg-subtle hover:text-ink [&>svg]:text-muted hover:[&>svg]:text-ink aria-expanded:bg-subtle",
  ghost: "text-foreground hover:bg-subtle hover:text-ink [&>svg]:text-muted hover:[&>svg]:text-ink aria-expanded:bg-subtle aria-pressed:bg-subtle aria-pressed:text-ink",
  destructive: "bg-destructive text-surface shadow-xs hover:bg-destructive/90",
};

// xs 24px (row actions, inline), sm 28px (toolbars, cards), md 30px (forms, page actions), lg 36px (empty-state and start actions).
const SIZES: Record<ButtonSize, string> = {
  xs: "h-6 gap-1 rounded-[5px] text-xs",
  sm: "h-7 rounded-md text-xs",
  md: "h-control rounded-md text-body",
  lg: "h-9 gap-2 rounded-lg text-body",
};

// Padding and width are exclusive per shape, so no two classes fight (cn does not merge).
const PAD: Record<ButtonSize, string> = { xs: "px-1.5", sm: "px-2.5", md: "px-3", lg: "px-4" };
const SQUARE: Record<ButtonSize, string> = { xs: "w-6", sm: "w-7", md: "w-control", lg: "w-9" };

type Props = ComponentProps<"button"> & {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: LucideIcon;
  /** Shows a spinner and disables the button while an action runs. */
  loading?: boolean;
  /** Icon-only button: pass an aria-label. */
  iconOnly?: boolean;
  /** Hover/focus hint; defaults to the aria-label of an icon-only button. */
  tooltip?: ReactNode;
  /** Shortcut shown in the tooltip, e.g. <Kbd keys={["Mod", "Enter"]} inverted />. */
  shortcut?: ReactNode;
  /** Icon after the label (e.g. a chevron or an external-link mark). */
  trailingIcon?: LucideIcon;
};

export function Button({
  variant = "secondary",
  size = "md",
  icon: Icon,
  loading = false,
  iconOnly = false,
  tooltip,
  shortcut,
  trailingIcon: Trailing,
  className,
  disabled,
  children,
  type = "button",
  ...rest
}: Props) {
  const button = (
    <button
      type={type}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      className={cn(
        "inline-flex shrink-0 items-center justify-center gap-1.5 font-medium whitespace-nowrap transition-colors select-none",
        "disabled:pointer-events-none disabled:opacity-50 disabled:shadow-none",
        VARIANTS[variant],
        SIZES[size],
        iconOnly ? SQUARE[size] : PAD[size],
        className,
      )}
      {...rest}
    >
      {loading ? (
        <Loader2 aria-hidden className={cn("animate-spin motion-reduce:animate-none", size === "lg" ? "size-4" : "size-3.5")} />
      ) : Icon ? (
        <Icon aria-hidden className={cn("shrink-0", size === "lg" ? "size-4" : "size-3.5")} />
      ) : null}
      {children}
      {Trailing ? <Trailing aria-hidden className="-mr-0.5 size-3.5 opacity-70" /> : null}
    </button>
  );
  const tip = tooltip ?? (iconOnly ? rest["aria-label"] : undefined);
  return tip ? (
    <Tooltip content={tip} shortcut={shortcut}>
      {button}
    </Tooltip>
  ) : (
    button
  );
}
