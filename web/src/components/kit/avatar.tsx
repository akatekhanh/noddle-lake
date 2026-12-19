import { Bot, Users } from "lucide-react";
import { cn } from "./cn";

export type PrincipalKind = "user" | "group" | "service_principal";

/** One or two letters from a name or email ("ann@acme.example" -> "AN", "Data Eng" -> "DE"). */
export function initials(name: string): string {
  const base = name.split("@")[0]!.trim();
  const words = base.split(/[\s._-]+/).filter(Boolean);
  const letters = words.length > 1 ? `${words[0]![0]}${words[1]![0]}` : base.slice(0, 2);
  return letters.toUpperCase() || "?";
}

type AvatarProps = { name: string; kind?: PrincipalKind; size?: "xs" | "sm" | "md" | "lg"; className?: string };

const SIZES = { xs: "size-4 text-[8px]", sm: "size-5 text-[9px]", md: "size-6 text-[10px]", lg: "size-8 text-2xs" };
const ICON = { xs: "size-2.5", sm: "size-3", md: "size-3.5", lg: "size-4" };

/** Initials (users) or a kind icon (groups, service principals) in a neutral circle. */
export function Avatar({ name, kind = "user", size = "sm", className }: AvatarProps) {
  const Icon = kind === "group" ? Users : kind === "service_principal" ? Bot : null;
  return (
    <span
      aria-hidden
      className={cn(
        "inline-flex shrink-0 items-center justify-center rounded-full border border-border bg-subtle font-semibold text-ink",
        kind !== "user" && "rounded-md",
        SIZES[size],
        className,
      )}
    >
      {Icon ? <Icon className={ICON[size]} /> : initials(name)}
    </span>
  );
}

const KIND_LABEL: Record<PrincipalKind, string> = { user: "User", group: "Group", service_principal: "Service principal" };

type ChipProps = {
  name: string;
  kind?: PrincipalKind;
  /** Secondary line or note, e.g. "you" or an email. */
  note?: string;
  className?: string;
};

/** A principal in a table cell or grant list: avatar + name (+ note). */
export function PrincipalChip({ name, kind = "user", note, className }: ChipProps) {
  return (
    <span className={cn("inline-flex max-w-full min-w-0 items-center gap-1.5 align-middle", className)}>
      <Avatar name={name} kind={kind} size="sm" />
      <span className="truncate text-foreground" title={name}>
        {name}
      </span>
      {kind !== "user" ? <span className="sr-only">({KIND_LABEL[kind]})</span> : null}
      {note ? <span className="shrink-0 text-xs text-muted">{note}</span> : null}
    </span>
  );
}
