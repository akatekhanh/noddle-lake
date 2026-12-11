"use client";

import { FlaskConical } from "lucide-react";
import { useState, type FormEvent } from "react";
import { BrandMark, Button, ErrorBanner, Field, Input } from "@/components/kit";
import { isValidName } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { startSession } from "@/lib/session/session-actions";

/**
 * Development sign-in (ADR-016 default): pick a principal. The landing page
 * then sends account admins to /account and everyone else to their first
 * workspace; the workspace is chosen in the console, not here.
 */
export function SignInForm({ next, expired }: { next: string; expired: boolean }) {
  const [principal, setPrincipal] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [nameError, setNameError] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const name = principal.trim();
    if (!isValidName(name)) {
      setNameError("Use letters, digits, dot, dash or underscore (up to 64).");
      return;
    }
    setNameError(null);
    setPending(true);
    setError(null);
    try {
      await startSession(name);
      window.location.assign(safeNextPath(next));
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <div className="w-full max-w-sm rounded-lg border border-parchment bg-background p-6 shadow-pop">
      <BrandMark collapsed={false} />
      <div className="mt-5 flex items-center gap-2">
        <FlaskConical aria-hidden className="size-4 text-ochre-deep" />
        <h1 className="text-base font-semibold text-ink">Development sign-in</h1>
      </div>
      <p className="mt-1 text-xs text-muted">
        Signs you in with a static development token. The metastore accepts it only on a loopback address; it is never
        available in a deployed console.
      </p>
      {expired ? <p className="mt-3 text-xs text-foreground">Your session ended. Sign in again to continue.</p> : null}
      <form onSubmit={submit} className="mt-5 flex flex-col gap-4" noValidate>
        <Field id="principal" label="Principal name" hint="Any user name, e.g. alice. Account admins land in the account console." error={nameError}>
          <Input
            id="principal"
            autoComplete="username"
            autoFocus
            value={principal}
            onChange={(event) => setPrincipal(event.target.value)}
            aria-invalid={nameError ? true : undefined}
            aria-describedby={nameError ? "principal-error" : undefined}
          />
        </Field>
        {error ? <ErrorBanner error={error} /> : null}
        <Button type="submit" variant="primary" loading={pending}>
          Sign in
        </Button>
      </form>
    </div>
  );
}
