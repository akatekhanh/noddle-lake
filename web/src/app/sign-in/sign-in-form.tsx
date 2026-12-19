"use client";

import { FlaskConical } from "lucide-react";
import { useState, type FormEvent } from "react";
import { Button, ErrorBanner, Field, Input } from "@/components/kit";
import { isValidAccountName, isValidName } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { ACCOUNT_RULE, NAME_RULE } from "@/lib/session/rules";
import { startSession } from "@/lib/session/session-actions";
import type { SignInHost } from "./sign-in-host";

export type { SignInHost } from "./sign-in-host";

type Errors = { account?: string; principal?: string };

function validate(account: string, principal: string): Errors {
  const errors: Errors = {};
  if (account !== "" && !isValidAccountName(account)) errors.account = ACCOUNT_RULE;
  if (!isValidName(principal)) errors.principal = NAME_RULE;
  return errors;
}

/**
 * The static dev-token form of the account and workspace consoles, shown
 * under the SSO action only with LAKE_WEB_DEV_SIGN_IN=1 (never in a
 * deployment): name the account, then a principal in it. The metastore
 * accepts the dev token only with LAKE_DEV_AUTH on a loopback address. On a
 * console host (`host`) the server sends the session to its host: an
 * account host locks the account, a workspace host signs in to its
 * workspace.
 */
export function SignInForm({ next, host }: { next: string; host?: SignInHost }) {
  const locked = host?.kind === "account" ? host.account : undefined;
  const [account, setAccount] = useState(locked ?? "");
  const [principal, setPrincipal] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [errors, setErrors] = useState<Errors>({});

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const accountName = account.trim();
    const name = principal.trim();
    const found = validate(accountName, name);
    setErrors(found);
    if (found.account || found.principal) return;
    setPending(true);
    setError(null);
    try {
      const redirect = await startSession(name, accountName || undefined, host ? { next } : undefined);
      window.location.assign(redirect ?? safeNextPath(next));
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <section aria-labelledby="dev-sign-in-heading">
      <div className="flex items-center gap-2">
        <FlaskConical aria-hidden className="size-3.5 text-ink" />
        <h2 id="dev-sign-in-heading" className="text-xs font-semibold text-ink">
          Development sign-in
        </h2>
      </div>
      <p className="mt-1 text-xs text-muted">A static development token, accepted only by a metastore on a loopback address.</p>
      <form onSubmit={submit} className="mt-3 flex flex-col gap-3" noValidate>
        <Field id="account" label="Account" hint={locked ? "Set by this console's host." : "Optional. Empty means the development account."} error={errors.account}>
          <Input
            id="account"
            autoComplete="organization"
            readOnly={locked !== undefined}
            value={account}
            onChange={(event) => setAccount(event.target.value)}
            aria-invalid={errors.account ? true : undefined}
            aria-describedby={errors.account ? "account-error" : undefined}
          />
        </Field>
        <Field id="principal" label="Principal name" error={errors.principal}>
          <Input
            id="principal"
            autoComplete="username"
            value={principal}
            onChange={(event) => setPrincipal(event.target.value)}
            aria-invalid={errors.principal ? true : undefined}
            aria-describedby={errors.principal ? "principal-error" : undefined}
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
