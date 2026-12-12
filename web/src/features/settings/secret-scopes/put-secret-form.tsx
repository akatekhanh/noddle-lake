"use client";

import { useState } from "react";
import { Button, ErrorBanner, Field, Input, Textarea, useToast } from "@/components/kit";
import { usePutSecret } from "../queries";

const KEY = /^[A-Za-z0-9_.-]{1,128}$/;

/**
 * Puts a secret (WRITE on the scope). Write-only: the value goes straight to
 * the query gateway of the workspace's data plane with a data token (never
 * through the control plane), the form clears, and nothing reads it back.
 */
export function PutSecretForm({ workspaceId, scopeId, scopeName }: { workspaceId: string; scopeId: string; scopeName: string }) {
  const [key, setKey] = useState("");
  const [value, setValue] = useState("");
  const [touched, setTouched] = useState(false);
  const put = usePutSecret(workspaceId, scopeId);
  const { toast } = useToast();
  const keyError = touched && !KEY.test(key.trim()) ? "Use letters, digits, _, - and . (up to 128)." : null;
  const valueError = touched && value === "" ? "Enter the secret value." : null;

  const submit = () => {
    setTouched(true);
    if (!KEY.test(key.trim()) || value === "") return;
    put.mutate(
      { key: key.trim(), value },
      {
        onSuccess: () => {
          toast({ title: `Secret ${key.trim()} stored in ${scopeName}.` });
          setKey("");
          setValue("");
          setTouched(false);
        },
      },
    );
  };

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <Field id="secret-key" label="Key" hint="An existing key is overwritten." error={keyError}>
        <Input id="secret-key" autoComplete="off" value={key} onChange={(event) => setKey(event.target.value)} />
      </Field>
      <Field id="secret-value" label="Value" hint="Write-only: stored in the data plane, never shown, logged or audited." error={valueError}>
        <Textarea id="secret-value" mono rows={2} autoComplete="off" spellCheck={false} value={value} onChange={(event) => setValue(event.target.value)} />
      </Field>
      {put.error ? <ErrorBanner error={put.error} /> : null}
      <div>
        <Button type="submit" size="sm" variant="primary" loading={put.isPending}>
          Store secret
        </Button>
      </div>
    </form>
  );
}
