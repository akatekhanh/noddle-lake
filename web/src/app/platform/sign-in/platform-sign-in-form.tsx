"use client";

import { FlaskConical } from "lucide-react";
import { useState, type FormEvent } from "react";
import { Button, ErrorBanner, Field, Input } from "@/components/kit";
import { nextWithinConsole } from "@/lib/session/console-routing";
import { isValidName } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { NAME_RULE } from "@/lib/session/rules";
import { startPlatformSession } from "@/lib/session/session-actions";

/**
 * The static dev-token form of the platform console, under the SSO action
 * only with LAKE_WEB_DEV_SIGN_IN=1: sent as `Bearer devplatform:<name>`,
 * which the metastore accepts only with LAKE_DEV_AUTH on loopback. The name
 * must be one of the platform admins the metastore is configured with.
 */
export function PlatformSignInForm({ next }: { next: string }) {
  const [principal, setPrincipal] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [nameError, setNameError] = useState<string | null>(null);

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
    <section aria-labelledby="dev-platform-sign-in-heading">
      <div className="flex items-center gap-2">
        <FlaskConical aria-hidden className="size-3.5 text-ink" />
        <h2 id="dev-platform-sign-in-heading" className="text-xs font-semibold text-ink">
          Development sign-in
        </h2>
      </div>
      <p className="mt-1 text-xs text-muted">A static development token, accepted only by a metastore on a loopback address.</p>
      <form onSubmit={submit} className="mt-3 flex flex-col gap-3" noValidate>
        <Field id="platform-principal" label="Platform admin" hint="A name from the platform admins the metastore is configured with." error={nameError}>
          <Input
            id="platform-principal"
            autoComplete="username"
            value={principal}
            onChange={(event) => setPrincipal(event.target.value)}
            aria-invalid={nameError ? true : undefined}
            aria-describedby={nameError ? "platform-principal-error" : undefined}
          />
        </Field>
        {error ? <ErrorBanner error={error} /> : null}
        <Button type="submit" variant="secondary" loading={pending}>
          Sign in
        </Button>
      </form>
    </section>
  );
}
