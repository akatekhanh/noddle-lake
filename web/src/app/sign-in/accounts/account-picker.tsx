"use client";

import { ChevronRight } from "lucide-react";
import { useState } from "react";
import { Chip, cn, ErrorBanner } from "@/components/kit";
import { chooseAccount } from "@/lib/session/session-actions";

type Account = { name: string; deployment_mode?: string };

/** One row per account; choosing one posts to /auth/choose-account and follows its answer. */
export function AccountPicker({ accounts }: { accounts: Account[] }) {
  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);

  const choose = async (name: string) => {
    setPending(name);
    setError(null);
    try {
      window.location.assign(await chooseAccount(name));
    } catch (caught) {
      setError(caught);
      setPending(null);
    }
  };

  return (
    <div className="mt-4 flex flex-col gap-3">
      <ul className="flex flex-col gap-1" aria-label="Accounts">
        {accounts.map((a) => (
          <li key={a.name}>
            <button
              type="button"
              disabled={pending !== null}
              aria-busy={pending === a.name || undefined}
              onClick={() => void choose(a.name)}
              className={cn(
                "flex w-full items-center gap-2 rounded-md border border-border px-2.5 py-2 text-left transition-colors hover:bg-subtle",
                "focus-visible:outline-2 focus-visible:outline-offset-1 disabled:opacity-60",
              )}
            >
              <span className="min-w-0 flex-1 truncate font-mono text-xs font-medium text-ink">{a.name}</span>
              {a.deployment_mode ? <Chip tone="outline">{a.deployment_mode}</Chip> : null}
              <ChevronRight aria-hidden className="size-3.5 text-muted" />
            </button>
          </li>
        ))}
      </ul>
      {error ? <ErrorBanner error={error} /> : null}
    </div>
  );
}
