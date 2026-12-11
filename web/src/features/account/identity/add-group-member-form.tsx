"use client";

import { UserPlus } from "lucide-react";
import { useState } from "react";
import { Button, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { useAddGroupMembers } from "../queries";

/** Adds a user (or a nested group) to a group by name. */
export function AddGroupMemberForm({ groupId, groupName }: { groupId: string; groupName: string }) {
  const [name, setName] = useState("");
  const [touched, setTouched] = useState(false);
  const add = useAddGroupMembers(groupId);
  const { toast } = useToast();
  const error = touched && name.trim() === "" ? "Enter a user name." : null;

  const submit = () => {
    setTouched(true);
    const value = name.trim();
    if (value === "") return;
    add.mutate([value], {
      onSuccess: () => {
        toast({ title: `${value} added to ${groupName}.` });
        setName("");
        setTouched(false);
      },
    });
  };

  return (
    <form
      aria-label="Add group member"
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <Field id="group-member" label="User" hint="Membership reaches authorization before the change returns." error={error}>
            <Input id="group-member" autoComplete="off" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={error ? true : undefined} />
          </Field>
        </div>
        <Button type="submit" variant="primary" icon={UserPlus} loading={add.isPending} className="mt-5">
          Add
        </Button>
      </div>
      {add.error ? <ErrorBanner error={add.error} /> : null}
    </form>
  );
}
