"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import type { DataPlaneRegistration } from "@/lib/api/types";
import { useUpdateDataPlaneAgents } from "../../queries";

type Props = { plane: DataPlaneRegistration | null; onClose: () => void };

/** Registers one more agent identity on a customer data plane (updateDataPlaneAgents add). */
export function AddAgentDialog({ plane, onClose }: Props) {
  const [identity, setIdentity] = useState("");
  const [touched, setTouched] = useState(false);
  const update = useUpdateDataPlaneAgents(plane?.id ?? "");
  const { toast } = useToast();
  const error = touched && identity.trim() === "" ? "The CN of the agent's client certificate." : null;

  const close = () => {
    setIdentity("");
    setTouched(false);
    update.reset();
    onClose();
  };

  const submit = () => {
    setTouched(true);
    if (!plane || identity.trim() === "") return;
    const added = identity.trim();
    update.mutate(
      { add: [added] },
      {
        onSuccess: () => {
          toast({ title: `Agent ${added} added to ${plane.name}.` });
          close();
        },
      },
    );
  };

  return (
    <Dialog
      open={plane !== null}
      onOpenChange={(open) => (open ? undefined : close())}
      title="Add agent"
      description={plane ? `Another agent for ${plane.name}. It is accepted on its next connect.` : undefined}
      dismissible={identity === ""}
      footer={
        <>
          <Button onClick={close}>Cancel</Button>
          <Button variant="primary" loading={update.isPending} onClick={submit}>
            Add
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
        <Field id="agent-identity" label="Agent identity" hint="CN of the agent's client certificate; unique on the platform." error={error}>
          <Input id="agent-identity" className="font-mono" value={identity} onChange={(event) => setIdentity(event.target.value)} aria-invalid={error ? true : undefined} />
        </Field>
        {update.error ? <ErrorBanner error={update.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
