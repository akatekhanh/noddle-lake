"use client";

import { MessagesSquare, Plus } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Card, DataTable, PageBody, PageHeader, Toolbar, type Column } from "@/components/kit";
import { CopyId, ListEmpty, NameCell, PrincipalChip, RelativeTime, useListShortcuts } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { includesText } from "@/lib/format";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import type { QaSpaceSummary } from "../api";
import { callerLevel } from "../model";
import { useQaSpaces } from "../queries";
import { CreateSpaceDialog } from "./create-space-dialog";

function columns(root: string, me: string): Column<QaSpaceSummary>[] {
  return [
    {
      id: "title",
      header: "Title",
      flex: true,
      sortValue: (s) => s.title.toLowerCase(),
      cell: (s) => (
        <NameCell
          name={s.title}
          href={`${root}/qa/${s.id}`}
          secondary={
            <>
              {s.description ? <span className="break-words">{s.description}</span> : null}
              <CopyId value={s.id} short={8} label="Copy space id" />
            </>
          }
        />
      ),
    },
    {
      id: "assets",
      header: "Assets",
      numeric: true,
      sortValue: (s) => s.asset_count,
      cell: (s) => <span className="tabular-nums">{s.asset_count}</span>,
    },
    {
      id: "owner",
      header: "Owner",
      hideBelow: "md",
      sortValue: (s) => s.owner,
      cell: (s) => <PrincipalChip name={s.owner} />,
    },
    {
      id: "level",
      header: "Your access",
      hideBelow: "lg",
      cell: (s) => <span className="text-xs text-muted">{callerLevel(s, me) ?? "-"}</span>,
    },
    {
      id: "updated",
      header: "Updated",
      hideBelow: "sm",
      sortValue: (s) => s.updated_at,
      cell: (s) => <RelativeTime ms={s.updated_at} className="text-xs tabular-nums" />,
    },
  ];
}

/**
 * /w/<workspace>/qa: the Q&A spaces the caller may view (CAN_VIEW), by
 * title. Any member creates one and becomes its owner. `n` creates, `/`
 * focuses the filter.
 */
export function QaSpacesPage() {
  const { root } = useWorkspaceRoute();
  const { principal } = useSession();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const list = useQaSpaces();
  const [creating, setCreating] = useState(false);
  const filter = get("q") ?? "";
  useListShortcuts({ onNew: () => setCreating(true) });
  const rows = list.data?.filter((s) => filter === "" || includesText(s.title, filter) || includesText(s.description ?? "", filter) || includesText(s.owner, filter) || includesText(s.id, filter));
  const action = (
    <Button variant="primary" icon={Plus} onClick={() => setCreating(true)} aria-keyshortcuts="n">
      New space
    </Button>
  );
  return (
    <PageBody>
      <PageHeader
        title="Q&A spaces"
        icon={MessagesSquare}
        description="Ask questions about curated data in plain language. Every answer shows its SQL, and the SQL runs with the asker's own access."
        actions={action}
      />
      <Toolbar search={{ value: filter, onChange: (value) => patch({ q: value }), placeholder: "Filter by title, description, owner or id" }} />
      <Card flush>
        <DataTable
          aria-label="Q&A spaces"
          columns={columns(root, principal)}
          rows={rows}
          rowKey={(s) => s.id}
          error={list.error}
          onRetry={() => void list.refetch()}
          onRowClick={(s) => router.push(`${root}/qa/${s.id}`)}
          defaultSort={{ id: "title", desc: false }}
          empty={
            <ListEmpty
              filtered={Boolean(filter)}
              noun="spaces"
              onClear={() => patch({ q: null })}
              description="Create a space over a few tables, views or metric views, then ask it questions."
              action={action}
            />
          }
        />
      </Card>
      <CreateSpaceDialog open={creating} onOpenChange={setCreating} />
    </PageBody>
  );
}
