"use client";

import * as Tooltip from "@radix-ui/react-tooltip";
import { Binary, Braces, CalendarClock, CircleHelp, CircleSlash, Hash, ToggleLeft, Type, type LucideIcon } from "lucide-react";
import { FAMILY_LABEL, typeFamily, type TypeFamily } from "./column-types";

const ICONS: Record<TypeFamily, LucideIcon> = {
  number: Hash,
  text: Type,
  datetime: CalendarClock,
  boolean: ToggleLeft,
  binary: Binary,
  nested: Braces,
  null: CircleSlash,
  other: CircleHelp,
};

/** Icon of a column type family, muted, with no text of its own. */
export function TypeGlyph({ type, className = "size-3.5" }: { type: string | null | undefined; className?: string }) {
  const Icon = ICONS[typeFamily(type)];
  return <Icon aria-hidden className={`${className} shrink-0 text-muted`} />;
}

/**
 * The type icon of a result column with a tooltip naming the family and the
 * engine's type; screen readers get the same words.
 */
export function TypeIcon({ type }: { type: string }) {
  const family = typeFamily(type);
  const words = `${FAMILY_LABEL[family]}: ${type || "unknown type"}`;
  return (
    <Tooltip.Root>
      <Tooltip.Trigger asChild>
        <span className="inline-flex" data-type-family={family}>
          <TypeGlyph type={type} />
          <span className="sr-only">{words}</span>
        </span>
      </Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content side="top" sideOffset={6} className="z-50 rounded bg-ink px-2 py-1 font-mono text-[11px] text-surface">
          {words}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}
