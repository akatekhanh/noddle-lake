"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { isValidName } from "@/lib/session/dev-token";
import { NAME_RULE } from "@/lib/session/rules";
import { useRegisterDataPlane } from "../../queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

const URL_RULE = "Enter an http(s) URL, or leave it empty.";

/** Empty, or an absolute http(s) URL. */
function optionalUrl(value: string): boolean {
  const text = value.trim();
  if (text === "") return true;
  try {
    const url = new URL(text);
    return url.protocol === "http:" || url.protocol === "https:";
  } catch {
    return false;
  }
}

/**
 * Hybrid only: a customer data plane in the account's own cloud, with its
 * first agent identity and, optionally, the URLs of its query and AI gateways.
 */
export function RegisterDataPlaneDialog({ open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [identity, setIdentity] = useState("");
  const [gatewayUrl, setGatewayUrl] = useState("");
  const [aiGatewayUrl, setAiGatewayUrl] = useState("");
  const [touched, setTouched] = useState(false);
  const register = useRegisterDataPlane();
  const { toast } = useToast();
  const nameError = touched && !isValidName(name.trim()) ? NAME_RULE : null;
  const identityError = touched && identity.trim() === "" ? "The CN of the agent's client certificate." : null;
  const gatewayError = touched && !optionalUrl(gatewayUrl) ? URL_RULE : null;
  const aiGatewayError = touched && !optionalUrl(aiGatewayUrl) ? URL_RULE : null;

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setIdentity("");
      setGatewayUrl("");
      setAiGatewayUrl("");
      setTouched(false);
      register.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!isValidName(name.trim()) || identity.trim() === "" || !optionalUrl(gatewayUrl) || !optionalUrl(aiGatewayUrl)) return;
    register.mutate(
      { name: name.trim(), agentIdentity: identity.trim(), gatewayUrl: gatewayUrl.trim() || null, aiGatewayUrl: aiGatewayUrl.trim() || null },
      {
        onSuccess: (plane) => {
          toast({ title: `Data plane ${plane.name} registered.` });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Register data plane"
      description="A data plane in your own cloud account. It serves only this account; workspaces are assigned to it when they are created."
      dismissible={name === "" && identity === "" && gatewayUrl === "" && aiGatewayUrl === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={register.isPending} onClick={submit}>
            Register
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
        <Field id="plane-name" label="Name" hint="Unique in the account." error={nameError}>
          <Input id="plane-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={nameError ? true : undefined} />
        </Field>
        <Field id="plane-agent" label="First agent identity" hint="CN of the agent's client certificate; unique on the platform." error={identityError}>
          <Input id="plane-agent" className="font-mono" value={identity} onChange={(event) => setIdentity(event.target.value)} aria-invalid={identityError ? true : undefined} />
        </Field>
        <Field id="plane-gateway" label="Query gateway URL" hint="Optional. Where browsers reach this plane's query gateway (data tokens name it)." error={gatewayError}>
          <Input
            id="plane-gateway"
            className="font-mono"
            placeholder="https://gateway.example.com"
            value={gatewayUrl}
            onChange={(event) => setGatewayUrl(event.target.value)}
            aria-invalid={gatewayError ? true : undefined}
          />
        </Field>
        <Field id="plane-ai-gateway" label="AI gateway URL" hint="Optional. Where browsers and SDKs reach this plane's AI gateway." error={aiGatewayError}>
          <Input
            id="plane-ai-gateway"
            className="font-mono"
            placeholder="https://ai.example.com"
            value={aiGatewayUrl}
            onChange={(event) => setAiGatewayUrl(event.target.value)}
            aria-invalid={aiGatewayError ? true : undefined}
          />
        </Field>
        {register.error ? <ErrorBanner error={register.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
