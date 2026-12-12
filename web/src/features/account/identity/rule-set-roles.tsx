"use client";

import { AlertTriangle } from "lucide-react";
import { useState } from "react";
import { Button, Card, Chip, ErrorBanner, Field, Input, Select, Skeleton, useToast } from "@/components/kit";
import { isApiError } from "@/lib/api/errors";
import type { IdentityRole, RuleSet } from "@/lib/api/types";
import { useRuleSet, useUpdateRuleSet } from "./identity-queries";

type RoleInfo = { role: string; allows: string };

type Props = {
  /** Rule-set name (getRuleSet); null while the account id is loading. */
  name: string | null;
  roles: readonly RoleInfo[];
  /** The identity, in copy: "group analysts". */
  subject: string;
};

const KINDS = [
  { value: "users", label: "User" },
  { value: "groups", label: "Group" },
  { value: "servicePrincipals", label: "Service principal" },
];

const KIND_LABEL: Record<string, string> = { users: "user", groups: "group", servicePrincipals: "service principal" };

/** "groups/analysts" -> { kind: "group", name: "analysts" }. */
function splitPrincipal(principal: string): { kind: string; name: string } {
  const slash = principal.indexOf("/");
  if (slash < 0) return { kind: "", name: principal };
  return { kind: KIND_LABEL[principal.slice(0, slash)] ?? principal.slice(0, slash), name: principal.slice(slash + 1) };
}

function withPrincipal(rules: RuleSet["grant_rules"], role: IdentityRole, principal: string, add: boolean): RuleSet["grant_rules"] {
  const others = rules.filter((r) => r.role !== role);
  const current = rules.find((r) => r.role === role)?.principals ?? [];
  const principals = add ? [...new Set([...current, principal])] : current.filter((p) => p !== principal);
  return principals.length > 0 ? [...others, { role, principals }] : others;
}

/**
 * Roles on a group or service principal, kept in its rule set
 * (business-spec identity_objects.roles; not a ladder). Every change is a
 * read-modify-write with the etag of the rule set as last read; if someone
 * changed it in between, the server answers 409, the latest version is
 * loaded and the change has to be made again.
 */
export function RuleSetRoles({ name, roles, subject }: Props) {
  const ruleSet = useRuleSet(name);
  const update = useUpdateRuleSet(name ?? "");
  const { toast } = useToast();
  const [role, setRole] = useState<string>(roles[0]?.role ?? "");
  const [kind, setKind] = useState("users");
  const [who, setWho] = useState("");
  const conflict = isApiError(update.error) && update.error.status === 409;

  const apply = (target: IdentityRole, principal: string, add: boolean) => {
    if (!ruleSet.data) return;
    update.mutate(
      { current: ruleSet.data, change: (rules) => withPrincipal(rules, target, principal, add) },
      {
        onSuccess: () => {
          toast({ title: add ? `${target} granted to ${splitPrincipal(principal).name}.` : `${target} removed from ${splitPrincipal(principal).name}.` });
          if (add) setWho("");
        },
      },
    );
  };

  if (ruleSet.isError) return <ErrorBanner error={ruleSet.error} onRetry={() => void ruleSet.refetch()} />;
  if (!ruleSet.data) return <Skeleton className="h-32 w-full" />;
  const rules = ruleSet.data.grant_rules;

  return (
    <div className="flex flex-col gap-3">
      {conflict ? (
        <div role="alert" className="flex items-start gap-2 rounded-md border border-ink px-3 py-2 text-xs text-foreground">
          <AlertTriangle aria-hidden className="mt-0.5 size-4 shrink-0 text-ink" />
          <p>
            <span className="font-semibold text-ink">Changed by someone else.</span> The roles below are the latest version; make your change again.
          </p>
        </div>
      ) : update.error ? (
        <ErrorBanner error={update.error} />
      ) : null}
      <Card title="Roles" description={`Roles on ${subject}. A manager does not hold the other role implicitly.`}>
        <ul aria-label="Roles" className="flex flex-col divide-y divide-border">
          {roles.map((info) => {
            const holders = rules.find((r) => r.role === info.role)?.principals ?? [];
            return (
              <li key={info.role} className="flex flex-col gap-1.5 py-2">
                <div>
                  <p className="text-[13px] font-medium text-ink">{info.role}</p>
                  <p className="text-xs text-muted">Allows: {info.allows}.</p>
                </div>
                <div className="flex flex-wrap gap-1" aria-label={`Holders of ${info.role}`}>
                  {holders.length === 0 ? (
                    <span className="text-xs text-muted">Nobody holds it directly.</span>
                  ) : (
                    holders.map((principal) => {
                      const { kind: holderKind, name: holderName } = splitPrincipal(principal);
                      return (
                        <Chip
                          key={principal}
                          tone="outline"
                          onRemove={update.isPending ? undefined : () => apply(info.role as IdentityRole, principal, false)}
                          removeLabel={`Remove ${info.role} from ${holderName}`}
                        >
                          {holderName}
                          {holderKind && holderKind !== "user" ? <span className="text-muted"> ({holderKind})</span> : null}
                        </Chip>
                      );
                    })
                  )}
                </div>
              </li>
            );
          })}
        </ul>
        <p className="mt-2 text-xs text-muted">Account admins hold the manager role on every identity; that is not listed here.</p>
      </Card>
      <Card title="Grant a role">
        <form
          className="grid grid-cols-1 gap-3 sm:grid-cols-2"
          onSubmit={(event) => {
            event.preventDefault();
            if (who.trim() !== "" && role !== "") apply(role as IdentityRole, `${kind}/${who.trim()}`, true);
          }}
        >
          <Field id="role-role" label="Role">
            <Select id="role-role" aria-label="Role" value={role} onValueChange={setRole} options={roles.map((r) => ({ value: r.role, label: r.role }))} />
          </Field>
          <Field id="role-kind" label="Principal type">
            <Select id="role-kind" aria-label="Principal type" value={kind} onValueChange={setKind} options={KINDS} />
          </Field>
          <div className="sm:col-span-2">
            <Field id="role-who" label="Principal" hint={kind === "servicePrincipals" ? "The service principal's application id." : "A user name or group name."}>
              <Input id="role-who" autoComplete="off" value={who} onChange={(event) => setWho(event.target.value)} />
            </Field>
          </div>
          <div className="sm:col-span-2">
            <Button type="submit" variant="primary" size="sm" loading={update.isPending} disabled={who.trim() === ""}>
              Grant role
            </Button>
          </div>
        </form>
      </Card>
    </div>
  );
}
