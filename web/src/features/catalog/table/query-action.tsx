"use client";

import { TerminalSquare } from "lucide-react";
import Link from "next/link";
import { GatedButton } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { Access } from "@/features/permissions/use-access";

const queryLink = "inline-flex h-8 items-center gap-1.5 rounded-md border border-border bg-surface px-3 text-[13px] font-medium text-foreground hover:bg-subtle";

/**
 * "Query": opens a SQL tab with a sample query on the table (?table= on the
 * SQL page). Without SELECT it stays visible but disabled, its tooltip
 * naming the missing privilege and the table, instead of failing later.
 */
export function QueryAction({ table, access }: { table: string; access: Access }) {
  const { root } = useWorkspaceRoute();
  if (access.can.select) {
    return (
      <Link href={`${root}/sql?table=${encodeURIComponent(table)}`} className={queryLink}>
        <TerminalSquare aria-hidden className="size-3.5" />
        Query
      </Link>
    );
  }
  return (
    <GatedButton allowed={false} checking={access.loading} reason={`${access.missing("SELECT") ?? ""}${access.known ? ` ${access.ask}` : ""}`} icon={TerminalSquare}>
      Query
    </GatedButton>
  );
}
