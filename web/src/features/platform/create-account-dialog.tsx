"use client";

import { useState } from "react";
import { Button, Dialog, useToast } from "@/components/kit";
import type { CreatedAccount } from "@/lib/api/types";
import { CreateAccountForm, emptyAccountForm, toCreateAccount, validateAccountForm, type AccountForm } from "./create-account-form";
import { accountConsoleUrl, currentWhere } from "./account-console-url";
import { DeploymentTokenPanel } from "./deployment-token-panel";
import { useCreateAccount } from "./queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

/**
 * Provisions a tenant (createAccount). A byoc account's one-time deployment
 * token replaces the form after creation; the dialog then closes only
 * through Done, never by an outside click.
 */
export function CreateAccountDialog({ open, onOpenChange }: Props) {
  const [form, setForm] = useState<AccountForm>(emptyAccountForm);
  const [touched, setTouched] = useState(false);
  const [created, setCreated] = useState<CreatedAccount | null>(null);
  const create = useCreateAccount();
  const { toast } = useToast();
  const errors = touched ? validateAccountForm(form) : {};

  const close = (next: boolean) => {
    if (!next) {
      setForm(emptyAccountForm());
      setTouched(false);
      setCreated(null);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (Object.keys(validateAccountForm(form)).length > 0) return;
    create.mutate(toCreateAccount(form), {
      onSuccess: (account) => {
        const target = accountConsoleUrl(account, currentWhere());
        toast({
          title: `Account ${account.name} created.`,
          description: target.kind === "host" ? `Account console: ${target.url}` : undefined,
        });
        if (account.deployment_token) setCreated(account);
        else close(false);
      },
    });
  };

  if (created?.deployment_token) {
    return (
      <Dialog
        open={open}
        onOpenChange={close}
        title="Account created"
        description={`${created.name} runs in its own BYOC deployment.`}
        dismissible={false}
        footer={
          <Button variant="primary" onClick={() => close(false)}>
            Done
          </Button>
        }
      >
        <DeploymentTokenPanel account={created.name} token={created.deployment_token} />
      </Dialog>
    );
  }

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create account"
      description="Provisions the account's metastore, default workspace and system catalog, and makes the first account admin."
      dismissible={form.name === "" && form.firstAdmin === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Create
          </Button>
        </>
      }
    >
      <CreateAccountForm form={form} onChange={setForm} errors={errors} error={create.error} onSubmit={submit} />
    </Dialog>
  );
}
