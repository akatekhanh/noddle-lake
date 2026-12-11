"use client";

import { Settings2 } from "lucide-react";
import { Chip, PageBody, PageHeader } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { MembersPanel } from "@/features/members/members-panel";
import { useIsAccountAdmin } from "@/lib/api/queries";

/**
 * /w/<workspace>/settings: this workspace's members. WORKSPACE_ADMINs (and
 * account admins, who hold it everywhere) add, remove and change levels;
 * members see the list read-only.
 */
export function SettingsPage() {
  const { workspace } = useWorkspaceRoute();
  const accountAdmin = useIsAccountAdmin();
  const editable = workspace.level === "WORKSPACE_ADMIN" || accountAdmin.data === true;
  return (
    <PageBody>
      <PageHeader
        title="Settings"
        icon={Settings2}
        eyebrow={workspace.name}
        description={
          editable
            ? "Members of this workspace. A principal acts only in workspaces it is a member of; workspace admins manage members and every job here, with no data access."
            : "Members of this workspace. Only workspace admins can change them."
        }
        facts={
          <span className="flex items-center gap-1.5">
            Your level <Chip tone={workspace.level === "WORKSPACE_ADMIN" ? "accent" : "neutral"}>{workspace.level === "WORKSPACE_ADMIN" ? "Workspace admin" : "Member"}</Chip>
          </span>
        }
      />
      <MembersPanel workspace={workspace} editable={editable} />
    </PageBody>
  );
}
