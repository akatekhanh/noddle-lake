"use client";

import { PrincipalChip as KitPrincipalChip, type PrincipalKind } from "@/components/kit";
import { useOptionalSession } from "@/lib/session/session-context";

export type { PrincipalKind };

/** Kit PrincipalChip that marks the signed-in caller "you" (when there is an account session); "-" when the name is missing. */
export function PrincipalChip({ name, kind = "user" }: { name: string | null | undefined; kind?: PrincipalKind }) {
  const principal = useOptionalSession()?.principal;
  if (!name) return <span className="text-muted">-</span>;
  return <KitPrincipalChip name={name} kind={kind} note={name === principal ? "you" : undefined} />;
}
