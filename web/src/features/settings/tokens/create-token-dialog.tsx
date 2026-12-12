"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { ShownOnce } from "@/features/credentials/shown-once";
import { useCreateToken } from "../queries";

type Props = { workspaceId: string; open: boolean; onOpenChange: (open: boolean) => void };

const DAY = 86_400;
/** createToken lifetime_seconds bounds: 60 s to 90 days. */
const MAX_DAYS = 90;

/** Creates a personal access token (CAN_USE on tokens); its value is shown once, here. */
export function CreateTokenDialog({ workspaceId, open, onOpenChange }: Props) {
  const [comment, setComment] = useState("");
  const [days, setDays] = useState("30");
  const [touched, setTouched] = useState(false);
  const create = useCreateToken(workspaceId);
  const { toast } = useToast();
  const issued = create.data;
  const lifetime = Number(days);
  const daysError = touched && !(Number.isInteger(lifetime) && lifetime >= 1 && lifetime <= MAX_DAYS) ? `Enter 1 to ${MAX_DAYS} days.` : null;

  const close = (next: boolean) => {
    if (!next) {
      setComment("");
      setDays("30");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!(Number.isInteger(lifetime) && lifetime >= 1 && lifetime <= MAX_DAYS)) return;
    create.mutate(
      { comment: comment.trim() || undefined, lifetime_seconds: lifetime * DAY },
      { onSuccess: () => toast({ title: "Token created. Copy it now." }) },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title={issued ? "New token" : "Generate token"}
      description={issued ? undefined : "A personal access token acts as you in this workspace's APIs until it expires or is revoked."}
      dismissible={!issued && comment === ""}
      footer={
        issued ? (
          <Button variant="primary" onClick={() => close(false)}>
            Done
          </Button>
        ) : (
          <>
            <Button onClick={() => close(false)}>Cancel</Button>
            <Button variant="primary" loading={create.isPending} onClick={submit}>
              Generate
            </Button>
          </>
        )
      }
    >
      {issued ? (
        <ShownOnce instruction="Use it as a bearer token; anyone holding it acts as you." values={[{ label: "Token", value: issued.token_value ?? "" }]} />
      ) : (
        <form
          className="flex flex-col gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          <Field id="token-comment" label="Comment" hint="What the token is for.">
            <Input id="token-comment" value={comment} onChange={(event) => setComment(event.target.value)} />
          </Field>
          <Field id="token-days" label="Lifetime (days)" error={daysError}>
            <Input id="token-days" inputMode="numeric" value={days} onChange={(event) => setDays(event.target.value)} />
          </Field>
          {create.error ? <ErrorBanner error={create.error} /> : null}
          <button type="submit" hidden />
        </form>
      )}
    </Dialog>
  );
}
