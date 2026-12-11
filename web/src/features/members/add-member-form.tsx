"use client";

import { UserPlus } from "lucide-react";
import { useState } from "react";
import { Button, ErrorBanner, Field, Input, Select, useToast } from "@/components/kit";
import { useGroups } from "@/lib/api/queries";
import type { WorkspaceLevel } from "@/lib/api/types";
import { addChange, levelLabel, LEVELS } from "./member-roles";
import { useUpdateWorkspaceMembers } from "./queries";

type Props = { workspaceId: string; workspaceName: string };

/** Adds a user or an account group to a workspace at a level. */
export function AddMemberForm({ workspaceId, workspaceName }: Props) {
  const [principal, setPrincipal] = useState("");
  const [level, setLevel] = useState<WorkspaceLevel>("MEMBER");
  const [touched, setTouched] = useState(false);
  const groups = useGroups();
  const update = useUpdateWorkspaceMembers(workspaceId);
  const { toast } = useToast();
  const error = touched && principal.trim() === "" ? "Enter a user or group name." : null;

  const submit = () => {
    setTouched(true);
    const name = principal.trim();
    if (name === "") return;
    update.mutate([addChange(name, level)], {
      onSuccess: () => {
        toast({ title: `${name} added to ${workspaceName} as ${levelLabel(level).toLowerCase()}.` });
        setPrincipal("");
        setTouched(false);
      },
    });
  };

  return (
    <form
      aria-label="Add member"
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <div className="grid grid-cols-1 gap-2 sm:grid-cols-[1fr_10rem_auto] sm:items-start">
        <Field id="member-principal" label="User or group" error={error}>
          <Input
            id="member-principal"
            list="member-groups"
            autoComplete="off"
            value={principal}
            onChange={(event) => setPrincipal(event.target.value)}
            aria-invalid={error ? true : undefined}
          />
          <datalist id="member-groups">
            {groups.data?.map((group) => <option key={group.id} value={group.displayName} />)}
          </datalist>
        </Field>
        <Field id="member-level" label="Level">
          <Select
            id="member-level"
            aria-label="Level"
            value={level}
            onValueChange={(value) => setLevel(value as WorkspaceLevel)}
            options={LEVELS}
          />
        </Field>
        <Button type="submit" variant="primary" icon={UserPlus} loading={update.isPending} className="sm:mt-5">
          Add
        </Button>
      </div>
      {update.error ? <ErrorBanner error={update.error} /> : null}
    </form>
  );
}
