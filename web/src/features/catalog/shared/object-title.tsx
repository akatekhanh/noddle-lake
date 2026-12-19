import type { ReactNode } from "react";
import { ObjectIcon, type ObjectIconKind } from "@/components/patterns";

/**
 * A securable page's title: its ObjectIcon on a tinted tile, then the name
 * (PageHeader title). The tile is decorative; the breadcrumbs and facts
 * name the kind.
 */
export function ObjectTitle({ kind, name, browseOnly = false }: { kind: ObjectIconKind; name: ReactNode; browseOnly?: boolean }) {
  return (
    <span className="inline-flex min-w-0 items-center gap-2.5">
      <ObjectIcon kind={kind} size="md" tile browseOnly={browseOnly} />
      <span className="min-w-0 break-words">{name}</span>
    </span>
  );
}
