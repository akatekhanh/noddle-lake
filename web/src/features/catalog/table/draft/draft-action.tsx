"use client";

import { PenLine } from "lucide-react";
import { useState } from "react";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceProduct } from "@/consoles/workspace/workspace-context";
import type { Access } from "@/features/permissions/use-access";
import type { TableInfo } from "@/lib/api/types";
import { DraftDialog } from "./draft-dialog";

/** Why "Draft descriptions" is disabled for this caller and table, or null when it may run. */
export function draftBlock(table: TableInfo, access: Access, opts: { system: boolean; aiEnabled: boolean }): string | null {
  if (opts.system) return "System tables are read-only; their descriptions come with the platform.";
  if ((table.table_type as string) === "FOREIGN") return "A foreign table mirrors a remote database; describe it there.";
  if (!opts.aiEnabled) return "Needs the AI platform in this workspace, with a chat serving endpoint you can query.";
  if (access.known && !access.can.modify) return `${access.missing("MODIFY") ?? "Needs MODIFY on this table."} ${access.ask}`.trim();
  return null;
}

/**
 * "Draft descriptions" on a table page: disabled with the reason without
 * MODIFY (its owner holds it), on system and foreign tables, or without the
 * AI platform; otherwise it opens the draft dialog.
 */
export function DraftDescriptionsAction({ table, fullName, access, system }: { table: TableInfo; fullName: string; access: Access; system: boolean }) {
  const products = useWorkspaceProduct();
  const [open, setOpen] = useState(false);
  const reason = draftBlock(table, access, { system, aiEnabled: products?.enabled.includes("ai") ?? false });
  return (
    <>
      <GatedButton allowed={reason === null && access.known} reason={reason ?? "Checking your access..."} icon={PenLine} onClick={() => setOpen(true)}>
        Draft descriptions
      </GatedButton>
      {reason === null ? <DraftDialog open={open} onOpenChange={setOpen} table={table} fullName={fullName} access={access} /> : null}
    </>
  );
}
