"use client";

import Link from "next/link";
import { SlideOver } from "@/components/kit";
import { workspaceRoot } from "@/consoles/workspace/areas";
import { MembersPanel } from "@/features/members/members-panel";
import type { AccountWorkspace } from "@/lib/api/types";

function plural(count: number, noun: string): string {
  return `${count} ${noun}${count === 1 ? "" : "s"}`;
}

/** Detail of one workspace for the account admin: its members and levels. */
export function MembersSlideOver({ workspace, onClose }: { workspace: AccountWorkspace | null; onClose: () => void }) {
  return (
    <SlideOver
      open={workspace !== null}
      onOpenChange={(open) => !open && onClose()}
      title={workspace?.name ?? ""}
      subtitle={workspace ? `${plural(workspace.member_count, "member")}, ${plural(workspace.admin_count, "workspace admin")}` : undefined}
      actions={
        workspace ? (
          <Link
            href={`${workspaceRoot(workspace.name)}/catalog`}
            className="mr-1 text-xs font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent"
          >
            Open workspace
          </Link>
        ) : null
      }
      expandable
    >
      {workspace ? <MembersPanel workspace={workspace} editable view="account" /> : null}
    </SlideOver>
  );
}
