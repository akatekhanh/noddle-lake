"use client";

import { Chip, Select, useToast } from "@/components/kit";
import type { WorkspaceLevel, WorkspaceMember } from "@/lib/api/types";
import { levelChange, levelLabel, levelOf, LEVELS } from "./member-roles";
import { useUpdateWorkspaceMembers } from "./queries";

type Props = { workspaceId: string; member: WorkspaceMember; editable: boolean };

/** A member's level: a chip, or a select for workspace admins. */
export function LevelCell({ workspaceId, member, editable }: Props) {
  const update = useUpdateWorkspaceMembers(workspaceId);
  const { toast } = useToast();
  const level = levelOf(member);
  if (!editable) return <Chip tone={level === "WORKSPACE_ADMIN" ? "accent" : "neutral"}>{levelLabel(level)}</Chip>;
  return (
    <div className="w-40">
      <Select
        size="sm"
        aria-label={`Level of ${member.principal}`}
        value={level}
        disabled={update.isPending}
        options={LEVELS}
        onValueChange={(next) => {
          if (next === level) return;
          update.mutate([levelChange(member, next as WorkspaceLevel)], {
            onSuccess: () => toast({ title: `${member.principal} is now ${levelLabel(next as WorkspaceLevel).toLowerCase()}.` }),
            onError: (error) => toast({ title: "Level not changed", description: error.message, tone: "error" }),
          });
        }}
      />
    </div>
  );
}
