"use client";

import { ShieldCheck } from "lucide-react";
import { useState, type FormEvent } from "react";
import { BrandMark, Button, ErrorBanner, Field, Input } from "@/components/kit";
import { DevUsers } from "@/app/sign-in/dev-users";
import { nextWithinConsole } from "@/lib/session/console-routing";
import { personaKey, personasFor, type DevPersona } from "@/lib/session/dev-personas";
import { isValidName } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { NAME_RULE } from "@/lib/session/rules";
import { startPlatformSession } from "@/lib/session/session-actions";

const PERSONAS = personasFor(["platform"]);

/**
 * Development sign-in of the platform console (ADR-024): its own session
 * kind, sent as `Bearer devplatform:<name>`. The name must be one of the
 * platform admins the metastore is configured with; nothing here opens an
 * account or workspace console.
 */
export function PlatformSignInForm({ next, expired }: { next: string; expired: boolean }) {
  const [principal, setPrincipal] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);

  const choose = (p: DevPersona) => {
    setSelected(personaKey(p));
    setPrincipal(p.principal);
    setNameError(null);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const name = principal.trim();
    if (!isValidName(name)) {
      setNameError(NAME_RULE);
      return;
    }
    setNameError(null);
    setPending(true);
    setError(null);
    try {
      await startPlatformSession(name);
      window.location.assign(nextWithinConsole("platform", safeNextPath(next)));
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <div className="w-full max-w-sm rounded-lg border border-border bg-surface p-6 shadow-pop">
      <BrandMark collapsed={false} console="Platform console" />
      <div className="mt-5 flex items-center gap-2">
        <ShieldCheck aria-hidden className="size-4 text-ink" />
        <h1 className="text-base font-semibold text-ink">Platform sign-in</h1>
      </div>
      <p className="mt-1 text-xs text-muted">
        For platform staff only. Manages accounts as records; it never opens an account&apos;s catalogs, data, identities, jobs or
        audit log. Development tokens only, accepted on a loopback address.
      </p>
      {expired ? <p className="mt-3 text-xs text-foreground">Your session ended. Sign in again to continue.</p> : null}
      <form onSubmit={submit} className="mt-5 flex flex-col gap-4" noValidate>
        <Field id="platform-principal" label="Platform admin" hint="A name from the platform admins the metastore is configured with." error={nameError}>
          <Input
            id="platform-principal"
            autoComplete="username"
            autoFocus
            value={principal}
            onChange={(event) => {
              setPrincipal(event.target.value);
              setSelected(null);
            }}
            aria-invalid={nameError ? true : undefined}
            aria-describedby={nameError ? "platform-principal-error" : undefined}
          />
        </Field>
        {error ? <ErrorBanner error={error} /> : null}
        <Button type="submit" variant="primary" loading={pending}>
          Sign in
        </Button>
      </form>
      <DevUsers personas={PERSONAS} selected={selected} onSelect={choose} />
    </div>
  );
}
