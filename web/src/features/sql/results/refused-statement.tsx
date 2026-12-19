"use client";

import { useQuery } from "@tanstack/react-query";
import { Copy, ExternalLink, Lock } from "lucide-react";
import Link from "next/link";
import { Button, useToast } from "@/components/kit";
import { LockedState } from "@/components/patterns";
import { useCatalogHref } from "@/features/catalog/use-catalog-href";
import { askLine } from "@/features/permissions/access";
import { ApiError, describeError, message } from "@/lib/api/errors";
import type { RefusedSecurable } from "@/lib/api/types";
import { explainRefusal, issueMessage } from "../access/access-lint";
import { ACCESS_STALE_MS, type AccessResolver } from "../access/table-access";
import { useAccessResolver } from "../access/use-table-access";
import type { TabRun } from "../run/use-statement-runs";

// A statement the server refused (PERMISSION_DENIED) shown as the editor's
// access cue rather than raw error text (architecture.yaml
// web_app.access_cues.actions and refusals): the table the caller lacks the
// privilege for, the privilege, and whom to ask. The server names them in
// the error's details (G1); only when it names none does the console find
// the table the way the linter does. The server's own words stay in a
// disclosure.

/** The business-spec sentence (flows.read_table) for when no table can be named. */
const FALLBACK = describeError(new ApiError(403, { error_code: "PERMISSION_DENIED", message: message("permission_denied_select") })).detail;

/** The refused securable, the privilege missing on it, and its owner when the caller can see it. */
type Located = { fullName: string; privilege: string; owner: string | null; browseOnly: boolean };

/** "You don't have SELECT on main.hr.salaries (browse only). Ask its owner ..." */
function locatedMessage(l: Located): string {
  return `You don't have ${l.privilege} on ${l.fullName}${l.browseOnly ? " (browse only)" : ""}. ${askLine(l.owner ?? undefined, "table")}`;
}

/** The server's named table, with its owner looked up for the ask line (a failed lookup still names it). */
async function fromDetails(named: RefusedSecurable, resolve: AccessResolver): Promise<Located> {
  const access = await resolve(named.full_name).catch(() => null);
  const visible = access?.kind === "visible" ? access : null;
  return { fullName: named.full_name, privilege: named.privilege, owner: visible?.owner ?? null, browseOnly: visible?.browseOnly ?? false };
}

/** The linter's guess, when the server named nothing. */
async function fromLint(sql: string, context: { catalog: string; schema: string }, resolve: AccessResolver): Promise<{ located: Located | null; missing: string | null }> {
  const issue = await explainRefusal(sql, context, resolve);
  if (!issue) return { located: null, missing: null };
  if (issue.problem === "missing") return { located: null, missing: issueMessage(issue) };
  return { located: { fullName: issue.fullName, privilege: issue.problem, owner: issue.owner, browseOnly: issue.browseOnly }, missing: null };
}

export function RefusedStatement({ run, error }: { run: TabRun; error: ApiError }) {
  const { toast } = useToast();
  const resolve = useAccessResolver();
  const catalogHref = useCatalogHref();
  // The table the server named (G1); else, for warehouse statements, the linter's guess.
  // Mart queries name marts, not catalog tables: nothing to look up.
  const named = error.details.find((d) => d.securable_type === "table") ?? null;
  const context = run.kind === "warehouse" ? (run.context ?? { catalog: "", schema: "" }) : null;
  const explained = useQuery({
    queryKey: ["sql", "refusal", run.sql, context?.catalog ?? "", context?.schema ?? "", named?.full_name ?? "", named?.privilege ?? ""],
    queryFn: async () => (named ? { located: await fromDetails(named, resolve), missing: null } : fromLint(run.sql, context!, resolve)),
    enabled: named !== null || context !== null,
    staleTime: ACCESS_STALE_MS,
    retry: false,
  });
  const located = explained.data?.located ?? (named ? { fullName: named.full_name, privilege: named.privilege, owner: null, browseOnly: false } : null);
  const raw = `${error.code}: ${error.detail || error.title}`;
  // Refusals that are not about a table (another account's gateway, outside the workspace) keep the server's sentence.
  const server = error.detail && !error.detail.toLowerCase().includes("select on this table") ? error.detail : FALLBACK;
  const checking = explained.isPending && context !== null && named === null;
  const sentence = located ? locatedMessage(located) : (explained.data?.missing ?? (checking ? "Checking which table this statement could not read..." : server));
  const [catalog, schema, table] = located ? located.fullName.split(".") : [];

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(`Permission denied: ${sentence} (${raw})`);
      toast({ title: "Error copied." });
    } catch {
      toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" });
    }
  };

  const disclosure = (
    <details className="text-xs text-muted">
      <summary className="cursor-pointer select-none">Server message</summary>
      <code className="mt-1 block font-mono text-[11px] break-words whitespace-pre-wrap text-foreground">{raw}</code>
    </details>
  );
  return (
    <div role="alert" aria-label="Permission denied" className="flex flex-col gap-2">
      {located ? (
        <div className="rounded-md border border-border bg-surface">
          <LockedState
            compact
            privilege={located.privilege}
            securable={located.fullName}
            ask={askLine(located.owner ?? undefined, "table")}
            note={located.browseOnly ? "You can still see its metadata." : undefined}
            action={
              catalog && schema && table ? (
                <Link href={catalogHref(catalog, schema, table)} className="inline-flex items-center gap-1 text-xs font-medium text-accent hover:underline">
                  <ExternalLink aria-hidden className="size-3" />
                  Open {located.fullName} in Catalog explorer
                </Link>
              ) : null
            }
          />
        </div>
      ) : (
        <div className="flex w-full items-start gap-2 rounded-md border border-border bg-surface px-3 py-2">
          <Lock aria-hidden className="mt-0.5 size-3.5 shrink-0 text-ink/70" />
          <div className="min-w-0 flex-1 text-xs leading-5">
            <p className="font-semibold text-ink">Permission denied</p>
            <p className="break-words text-foreground">{sentence}</p>
          </div>
        </div>
      )}
      <div className="flex items-start justify-between gap-2">
        {disclosure}
        <Button size="sm" variant="ghost" icon={Copy} onClick={() => void copy()}>
          Copy error
        </Button>
      </div>
    </div>
  );
}
