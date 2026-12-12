"use client";

import { Copy, Eye, EyeOff, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, Dialog, ErrorBanner, Skeleton, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { formatCountdown, useNow } from "@/features/insights/format";
import { generateDatabaseCredential, type DatabaseCredential } from "@/lib/api/endpoints/oltp";
import type { DatabaseInstance } from "@/lib/api/types";

// "Connect": a short-lived Postgres login issued by the data plane
// (generateDatabaseCredential through the query gateway). It lives only in
// this dialog's state - never in the query cache, storage or the URL - and
// is gone when the dialog closes. The countdown follows expires_at.

const MASK = "********";

function shellQuote(value: string): string {
  return `'${value.replaceAll("'", `'\\''`)}'`;
}

/** psql, JDBC and URI forms of a login; `secret` false masks the password for display. */
export function connectionStrings(c: DatabaseCredential, secret = true) {
  const password = secret ? c.password : MASK;
  const enc = (v: string) => (secret ? encodeURIComponent(v) : v);
  return {
    psql: `PGPASSWORD=${secret ? shellQuote(c.password) : MASK} psql "host=${c.host} port=${c.port} dbname=${c.database} user=${c.username} sslmode=require"`,
    jdbc: `jdbc:postgresql://${c.host}:${c.port}/${c.database}?user=${enc(c.username)}&password=${enc(password)}&sslmode=require`,
    uri: `postgresql://${enc(c.username)}:${enc(password)}@${c.host}:${c.port}/${c.database}?sslmode=require`,
  };
}

function CopyRow({ label, shown, value }: { label: string; shown: string; value: string }) {
  const { toast } = useToast();
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      toast({ title: `${label} copied.`, description: "It stops working when the login expires." });
    } catch {
      toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" });
    }
  };
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-foreground">{label}</span>
        <Button size="sm" variant="ghost" icon={Copy} aria-label={`Copy ${label}`} onClick={() => void copy()}>
          Copy
        </Button>
      </div>
      <code className="block rounded-md border border-border bg-subtle px-2 py-1.5 font-mono text-[11px] break-all text-foreground">{shown}</code>
    </div>
  );
}

type Login = { phase: "loading" } | { phase: "ready"; credential: DatabaseCredential } | { phase: "failed"; error: unknown };

function ConnectBody({ instance }: { instance: DatabaseInstance }) {
  const { workspace } = useWorkspaceRoute();
  const [login, setLogin] = useState<Login>({ phase: "loading" });
  const [reveal, setReveal] = useState(false);
  const started = useRef(false);

  const request = () =>
    generateDatabaseCredential(workspace.name, instance.name).then(
      (credential) => setLogin({ phase: "ready", credential }),
      (error: unknown) => setLogin({ phase: "failed", error }),
    );

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    void request();
    // Issue one login per opening; "New login" asks for another.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const ready = login.phase === "ready" ? login.credential : null;
  const now = useNow(ready !== null, 1000);
  const remaining = ready ? ready.expires_at - now : 0;
  const expired = ready !== null && remaining <= 0;

  const renew = () => {
    setLogin({ phase: "loading" });
    setReveal(false);
    void request();
  };

  if (login.phase === "loading") {
    return (
      <div aria-busy className="flex flex-col gap-2">
        <Skeleton className="h-4 w-48" />
        <Skeleton className="h-10 w-full" />
        <Skeleton className="h-10 w-full" />
      </div>
    );
  }
  if (login.phase === "failed") return <ErrorBanner error={login.error} onRetry={renew} />;

  const credential = login.credential;
  const real = connectionStrings(credential, true);
  const shown = connectionStrings(credential, reveal);
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p role="timer" aria-live="off" className="text-xs text-foreground tabular-nums">
          {expired ? "This login has expired." : `Expires in ${formatCountdown(remaining)}`}
        </p>
        <div className="flex gap-1">
          {!expired ? (
            <Button size="sm" variant="ghost" icon={reveal ? EyeOff : Eye} onClick={() => setReveal((v) => !v)}>
              {reveal ? "Hide password" : "Show password"}
            </Button>
          ) : null}
          <Button size="sm" icon={RefreshCw} onClick={renew}>
            New login
          </Button>
        </div>
      </div>
      {expired ? (
        <p className="text-xs text-muted">Ask for a new login; expired ones are refused by Postgres.</p>
      ) : (
        <>
          <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1 text-xs">
            <dt className="text-muted">Host</dt>
            <dd className="font-mono break-all">{credential.host}</dd>
            <dt className="text-muted">Port</dt>
            <dd className="font-mono">{credential.port}</dd>
            <dt className="text-muted">Database</dt>
            <dd className="font-mono break-all">{credential.database}</dd>
            <dt className="text-muted">User</dt>
            <dd className="font-mono break-all">{credential.username}</dd>
            <dt className="text-muted">Password</dt>
            <dd className="font-mono break-all">{reveal ? credential.password : MASK}</dd>
          </dl>
          <CopyRow label="psql command" shown={shown.psql} value={real.psql} />
          <CopyRow label="JDBC URL" shown={shown.jdbc} value={real.jdbc} />
          <CopyRow label="Connection URI" shown={shown.uri} value={real.uri} />
        </>
      )}
    </div>
  );
}

type Props = { instance: DatabaseInstance; open: boolean; onOpenChange: (open: boolean) => void };

export function ConnectDialog({ instance, open, onOpenChange }: Props) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={`Connect to ${instance.name}`}
      description="A login valid for at most an hour, issued by your data plane for you alone; its role carries only what your grants allow. The console does not keep it."
      footer={<Button onClick={() => onOpenChange(false)}>Done</Button>}
    >
      {open ? <ConnectBody instance={instance} /> : null}
    </Dialog>
  );
}
