"use client";

import { AlertTriangle, Check, Copy } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/kit";

/**
 * The byoc deployment token from createAccount, shown once: the platform
 * keeps no copy it can show again. The deployment presents it as
 * `deployment:<token>` to pull its record and push health and usage.
 */
export function DeploymentTokenPanel({ account, token }: { account: string; token: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(token);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  return (
    <section aria-label="One-time deployment token" className="flex flex-col gap-3">
      <div role="note" className="flex items-start gap-2 rounded-md border border-ink px-3 py-2 text-xs text-foreground">
        <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-ink" />
        <div>
          <p className="font-semibold text-ink">Shown once</p>
          <p>
            Copy the deployment token of <span className="font-mono">{account}</span> now and hand it to the operator of its dedicated
            deployment. It cannot be shown again; closing this dialog discards it.
          </p>
        </div>
      </div>
      <label htmlFor="deployment-token" className="text-xs font-medium text-foreground">
        Deployment token
      </label>
      <div className="flex items-center gap-2">
        <input
          id="deployment-token"
          readOnly
          value={token}
          onFocus={(event) => event.currentTarget.select()}
          className="h-8 min-w-0 flex-1 rounded-md border border-border bg-subtle px-2.5 font-mono text-xs text-ink focus:border-accent focus:outline-none"
        />
        <Button icon={copied ? Check : Copy} onClick={() => void copy()}>
          {copied ? "Copied" : "Copy"}
        </Button>
      </div>
      <p className="text-xs text-muted">
        The deployment sends it as <code className="font-mono">deployment:&lt;token&gt;</code> to pull the account&apos;s record and quotas and to
        report health and usage. The platform never connects to the deployment.
      </p>
    </section>
  );
}
