import type { LucideIcon } from "lucide-react";
import { isValidElement, type ReactNode } from "react";
import { cn } from "./cn";

/** A lucide icon component, or a ready element (e.g. an ObjectIcon that draws its own tinted tile). */
export type IconLike = LucideIcon | ReactNode;

export type IconTileSize = "xs" | "sm" | "md" | "lg" | "xl";
/**
 * surface: bordered white tile (page headers, quick actions);
 * subtle: soft grey tile (card headers, nav, menus);
 * muted: soft grey tile with a muted glyph (empty states);
 * accent: accent fill, surface glyph - the active nav item only (architecture.yaml ui.rules);
 * ink: ink fill, surface glyph (initials of the current workspace).
 */
export type IconTileTone = "surface" | "subtle" | "muted" | "accent" | "ink";

const SIZE: Record<IconTileSize, string> = {
  xs: "size-5 rounded-[5px]",
  sm: "size-6 rounded-md",
  md: "size-7 rounded-md",
  lg: "size-9 rounded-lg",
  xl: "size-12 rounded-xl",
};
const GLYPH: Record<IconTileSize, string> = { xs: "size-3", sm: "size-3.5", md: "size-4", lg: "size-[18px]", xl: "size-6" };

const TONE: Record<IconTileTone, string> = {
  surface: "border border-border bg-surface text-ink shadow-xs",
  subtle: "bg-subtle text-foreground",
  muted: "bg-subtle text-muted",
  accent: "bg-accent text-surface",
  ink: "bg-ink text-surface",
};

/** True for an icon component (lucide's forwardRef objects, plain function components). */
export function isIconComponent(icon: IconLike): icon is LucideIcon {
  if (typeof icon === "function") return true;
  return typeof icon === "object" && icon !== null && !isValidElement(icon) && "$$typeof" in icon;
}

/** Renders an IconLike: a component gets `className`, an element is returned as is. */
export function renderIcon(icon: IconLike, className?: string): ReactNode {
  if (icon === null || icon === undefined || icon === false) return null;
  if (isIconComponent(icon)) {
    const Icon = icon;
    return <Icon aria-hidden className={className} />;
  }
  return icon;
}

type Props = {
  icon: IconLike;
  size?: IconTileSize;
  tone?: IconTileTone;
  /** Glyph colour override (e.g. "text-destructive" for an error state). */
  glyphClassName?: string;
  className?: string;
};

/**
 * Rounded square holding an icon: page headers, card headers, nav items,
 * empty states, quick actions. Neutral tones only; object tints come from
 * the patterns' ObjectIcon, which is passed in as an element and rendered
 * as is (it draws its own tile).
 */
export function IconTile({ icon, size = "md", tone = "surface", glyphClassName, className }: Props) {
  if (!isIconComponent(icon)) {
    return icon === null || icon === undefined ? null : <span className={cn("inline-flex shrink-0 items-center justify-center", className)}>{icon}</span>;
  }
  const Icon = icon;
  return (
    <span aria-hidden className={cn("inline-flex shrink-0 items-center justify-center", SIZE[size], TONE[tone], className)}>
      <Icon aria-hidden className={cn(GLYPH[size], "shrink-0", glyphClassName)} />
    </span>
  );
}

/** Rounded square with one or two initials (a workspace, an account). */
export function InitialsTile({ label, size = "sm", tone = "ink", className }: { label: string; size?: IconTileSize; tone?: IconTileTone; className?: string }) {
  return (
    <span
      aria-hidden
      className={cn(
        "inline-flex shrink-0 items-center justify-center font-semibold tracking-tight uppercase",
        SIZE[size],
        TONE[tone],
        size === "xs" ? "text-[9px]" : size === "sm" ? "text-[10px]" : size === "md" ? "text-2xs" : size === "lg" ? "text-xs" : "text-base",
        className,
      )}
    >
      {tileInitials(label)}
    </span>
  );
}

/** "analytics" -> "AN", "data-eng" -> "DE", "Acme Corp" -> "AC". */
export function tileInitials(label: string): string {
  const words = label.trim().split(/[\s._-]+/).filter(Boolean);
  const letters = words.length > 1 ? `${words[0]![0]}${words[1]![0]}` : (words[0] ?? "").slice(0, 2);
  return letters.toUpperCase() || "?";
}
