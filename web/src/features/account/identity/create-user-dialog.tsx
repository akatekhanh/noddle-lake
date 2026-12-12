"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { useCreateUser } from "./identity-queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

const EMAIL = /^[^\s@]+@[^\s@]+$/;

/** Adds an account user by email (createUser, ACCOUNT_ADMIN). */
export function CreateUserDialog({ open, onOpenChange }: Props) {
  const [userName, setUserName] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateUser();
  const { toast } = useToast();
  const error = touched && !EMAIL.test(userName.trim()) ? "Enter the user's email address." : null;

  const close = (next: boolean) => {
    if (!next) {
      setUserName("");
      setDisplayName("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!EMAIL.test(userName.trim())) return;
    create.mutate(
      { userName: userName.trim(), displayName: displayName.trim() || undefined },
      {
        onSuccess: (user) => {
          toast({ title: `User ${user.userName ?? userName.trim()} added.` });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Add user"
      description="The user joins the account users group; give them workspaces from each workspace's settings."
      dismissible={userName === "" && displayName === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Add user
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <Field id="user-name" label="Email" error={error}>
          <Input id="user-name" type="email" autoComplete="off" value={userName} onChange={(event) => setUserName(event.target.value)} aria-invalid={error ? true : undefined} />
        </Field>
        <Field id="user-display" label="Display name" hint="Optional.">
          <Input id="user-display" value={displayName} onChange={(event) => setDisplayName(event.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
