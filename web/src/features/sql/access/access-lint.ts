import { askLine } from "@/features/permissions/access";
import type { Token } from "../editor/sql-lexer";
import type { AccessResolver, TableAccess } from "./table-access";
import { fullNameOf, tableReferences, type NameContext, type TableReference } from "./table-refs";

// Access diagnostics for a SQL text: every table it names, resolved for the
// caller, and the ones the caller cannot use marked before anything runs
// (architecture.yaml web_app.access_cues.sql_editor). Errors: a name the
// caller cannot resolve. Warnings: a table they see but may not read
// (SELECT) or, as a write target, change (MODIFY). The server stays the
// authority; a lookup that fails says nothing.

export type AccessIssue = {
  fullName: string;
  /** missing: not found for the caller; else the privilege they lack. */
  problem: "missing" | "SELECT" | "MODIFY";
  owner: string | null;
  browseOnly: boolean;
};

export type AccessDiagnostic = AccessIssue & { from: number; to: number; severity: "error" | "warning"; message: string };

/** The sentence a cue shows for an issue. */
export function issueMessage(issue: AccessIssue): string {
  if (issue.problem === "missing") return `${issue.fullName}: not found, or you may not browse it.`;
  const browse = issue.browseOnly ? " (browse only)" : "";
  return `You don't have ${issue.problem} on ${issue.fullName}${browse}. ${askLine(issue.owner ?? undefined, "table")}`;
}

/** The issue a reference has given its table's access, or null when it is fine (or unknown). */
export function issueOf(ref: Pick<TableReference, "write">, access: TableAccess): AccessIssue | null {
  if (access.kind === "missing") return { fullName: access.fullName, problem: "missing", owner: null, browseOnly: false };
  if (access.kind !== "visible") return null;
  const lacking = ref.write ? access.modify === false && "MODIFY" : access.select === false && "SELECT";
  return lacking ? { fullName: access.fullName, problem: lacking, owner: access.owner, browseOnly: access.browseOnly } : null;
}

/** Resolves each distinct full name once. */
function memo(resolve: AccessResolver): AccessResolver {
  const seen = new Map<string, Promise<TableAccess>>();
  return (fullName) => {
    let found = seen.get(fullName);
    if (!found) {
      found = resolve(fullName).catch((): TableAccess => ({ kind: "unknown", fullName }));
      seen.set(fullName, found);
    }
    return found;
  };
}

/** Access diagnostics of `text`, in text order. */
export async function accessDiagnostics(text: string, context: NameContext, resolve: AccessResolver, tokens?: Token[]): Promise<AccessDiagnostic[]> {
  const lookup = memo(resolve);
  const refs = tableReferences(text, tokens).flatMap((ref) => {
    const fullName = fullNameOf(ref.parts, context);
    return fullName ? [{ ref, fullName }] : [];
  });
  const answers = await Promise.all(refs.map(({ fullName }) => lookup(fullName)));
  return refs.flatMap(({ ref }, index) => {
    const issue = issueOf(ref, answers[index]!);
    if (!issue) return [];
    return [{ ...issue, from: ref.from, to: ref.to, severity: issue.problem === "missing" ? ("error" as const) : ("warning" as const), message: issueMessage(issue) }];
  });
}

/**
 * Why a statement the server refused (PERMISSION_DENIED) was refused, as far
 * as the console can tell: the first table it names that the caller lacks
 * the privilege for, preferring a missing privilege over a missing table.
 */
export async function explainRefusal(sql: string, context: NameContext, resolve: AccessResolver): Promise<AccessIssue | null> {
  const found = await accessDiagnostics(sql, context, resolve);
  return found.find((d) => d.problem !== "missing") ?? found[0] ?? null;
}
