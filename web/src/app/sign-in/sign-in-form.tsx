"use client";

import { FlaskConical } from "lucide-react";
import { useState, type FormEvent } from "react";
import { BrandMark, Button, ErrorBanner, Field, Input } from "@/components/kit";
import { personaKey, personaTarget, personasFor, type DevPersona } from "@/lib/session/dev-personas";
import { isValidAccountName, isValidName } from "@/lib/session/dev-token";
import { safeNextPath } from "@/lib/session/request-guards";
import { ACCOUNT_RULE, NAME_RULE } from "@/lib/session/rules";
import { startSession } from "@/lib/session/session-actions";
import { DevUsers } from "./dev-users";
import { hostHints, hostLine, hostPersonas, type SignInHost } from "./sign-in-host";

export type { SignInHost } from "./sign-in-host";

const PERSONAS = personasFor(["account", "workspace"]);

type Errors = { account?: string; principal?: string };

function validate(account: string, principal: string): Errors {
  const errors: Errors = {};
  if (account !== "" && !isValidAccountName(account)) errors.account = ACCOUNT_RULE;
  if (!isValidName(principal)) errors.principal = NAME_RULE;
  return errors;
}

/**
 * Development sign-in of the account and workspace consoles (ADR-016
 * default): name the account, then a principal in it (ADR-024). The
 * landing page then sends account admins to /account and everyone else to
 * their first workspace; the workspace is chosen in the console, not here.
 * A dev user from the list fills both fields, and a workspace persona opens
 * its workspace when the page has no target of its own. On a console host
 * (`host`) the server sends the session to its host: an account host locks
 * the account, a workspace host signs in to its workspace.
 */
export function SignInForm({ next, expired, host }: { next: string; expired: boolean; host?: SignInHost }) {
  const locked = host?.kind === "account" ? host.account : undefined;
  const [account, setAccount] = useState(locked ?? "");
  const [principal, setPrincipal] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [errors, setErrors] = useState<Errors>({});
  const [persona, setPersona] = useState<DevPersona | null>(null);

  const choose = (p: DevPersona) => {
    setPersona(p);
    setAccount(locked ?? p.account ?? "");
    setPrincipal(p.principal);
    setErrors({});
  };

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
      const redirect = await startSession(name, accountName || undefined, host ? hostHints(persona, next) : undefined);
      window.location.assign(redirect ?? safeNextPath(persona ? personaTarget(persona, next) : next));
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <div className="w-full max-w-sm rounded-lg border border-border bg-surface p-6 shadow-pop">
      <BrandMark collapsed={false} />
      <div className="mt-5 flex items-center gap-2">
        <FlaskConical aria-hidden className="size-4 text-ink" />
        <h1 className="text-base font-semibold text-ink">Development sign-in</h1>
      </div>
      <p className="mt-1 text-xs text-muted">
        Signs you in with a static development token. The metastore accepts it only on a loopback address; it is never
        available in a deployed console.
      </p>
      {host ? <p className="mt-1 text-xs text-muted">{hostLine(host)}</p> : null}
      {host?.otherAccount ? (
        <p className="mt-3 text-xs text-foreground">You are signed in to account {host.otherAccount}, which this console does not serve.</p>
      ) : null}
      {expired ? <p className="mt-3 text-xs text-foreground">Your session ended. Sign in again to continue.</p> : null}
      <form onSubmit={submit} className="mt-5 flex flex-col gap-4" noValidate>
        <Field
          id="account"
          label="Account"
          hint={locked ? "Set by this console's host." : "Optional. Leave empty for the development account the local stack seeds."}
          error={errors.account}
        >
          <Input
            id="account"
            autoComplete="organization"
            readOnly={locked !== undefined}
            value={account}
            onChange={(event) => {
              setAccount(event.target.value);
              setPersona(null);
            }}
            aria-invalid={errors.account ? true : undefined}
            aria-describedby={errors.account ? "account-error" : undefined}
          />
        </Field>
        <Field id="principal" label="Principal name" hint="Any user name in the account, e.g. alice. Account admins land in the account console." error={errors.principal}>
          <Input
            id="principal"
            autoComplete="username"
            autoFocus
            value={principal}
            onChange={(event) => {
              setPrincipal(event.target.value);
              setPersona(null);
            }}
            aria-invalid={errors.principal ? true : undefined}
            aria-describedby={errors.principal ? "principal-error" : undefined}
          />
        </Field>
        {error ? <ErrorBanner error={error} /> : null}
        <Button type="submit" variant="primary" loading={pending}>
          Sign in
        </Button>
      </form>
      <DevUsers personas={host ? hostPersonas(PERSONAS, host) : PERSONAS} selected={persona ? personaKey(persona) : null} onSelect={choose} />
      {host?.kind === "bare" ? (
        <p className="mt-4 text-xs text-muted">
          Platform staff sign in on the platform host:{" "}
          <a href={host.platformUrl} className="font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent">
            platform console
          </a>
        </p>
      ) : null}
    </div>
  );
}
