"use client";

import { useState } from "react";
import { Button, Card, Chip, EmptyState, ErrorBanner, Field, Input, Skeleton, SlideOver } from "@/components/kit";
import type { SecurableType } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { useEffectivePermissions } from "../queries";
import { SourceLine } from "./source-line";

type Props = {
  open: boolean;
  onClose: () => void;
  type: SecurableType;
  fullName: string;
  /** Principal being explained ("" = you); kept in the URL by the caller. */
  principal: string;
  onPrincipalChange: (principal: string) => void;
  /** MANAGE holders may explain anyone's access; others only their own. */
  canManage: boolean;
  /** Names offered in the picker (e.g. principals with grants). */
  suggestions?: string[];
};

/** Effective privileges of one principal on a securable, each with its sources. */
export function ExplainAccess({ open, onClose, type, fullName, principal, onPrincipalChange, canManage, suggestions = [] }: Props) {
  const { principal: me } = useSession();
  const [draft, setDraft] = useState(principal);
  const who = principal === me ? "" : principal;
  const effective = useEffectivePermissions(type, fullName, who, open);
  const subject = who || `${me} (you)`;

  return (
    <SlideOver open={open} onOpenChange={(next) => !next && onClose()} title="Explain access" subtitle={`${type} ${fullName}`} expandable>
      <div className="flex flex-col gap-4">
        {canManage ? (
          <form
            className="flex items-end gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              onPrincipalChange(draft.trim());
            }}
          >
            <div className="min-w-0 flex-1">
              <Field id="explain-principal" label="Principal" hint="A user name; leave empty for yourself.">
                <Input
                  id="explain-principal"
                  list="explain-principals"
                  autoComplete="off"
                  placeholder={me}
                  value={draft}
                  onChange={(event) => setDraft(event.target.value)}
                />
                <datalist id="explain-principals">
                  {suggestions.map((name) => (
                    <option key={name} value={name} />
                  ))}
                </datalist>
              </Field>
            </div>
            <Button type="submit" className="mb-5">
              Explain
            </Button>
          </form>
        ) : (
          <p className="text-xs text-muted">Showing your own access. Holders of MANAGE can explain anyone&apos;s.</p>
        )}
        <p className="text-xs text-muted">
          Effective privileges of <span className="font-medium text-ink">{subject}</span>, checked from this workspace (catalog bindings
          apply). Sources explain each one; they are not the check itself.
        </p>
        {effective.isPending ? (
          <Skeleton className="h-32 w-full" />
        ) : effective.isError ? (
          <ErrorBanner error={effective.error} onRetry={() => void effective.refetch()} />
        ) : effective.data.privileges.length === 0 ? (
          <EmptyState kind="no-data" compact title="No effective privileges" description={`${subject} holds no privilege on this ${type}.`} />
        ) : (
          <Card flush>
            <ul aria-label="Effective privileges" className="divide-y divide-parchment">
              {effective.data.privileges.map((entry) => (
                <li key={entry.privilege} className="flex flex-col gap-1.5 px-4 py-2.5">
                  <div>
                    <Chip tone="accent">{entry.privilege}</Chip>
                  </div>
                  {entry.sources.length > 0 ? (
                    <ul className="flex flex-col gap-1">
                      {entry.sources.map((source, index) => (
                        <SourceLine key={index} source={source} />
                      ))}
                    </ul>
                  ) : (
                    <p className="text-xs text-muted">Effective, but no source was found to explain it.</p>
                  )}
                </li>
              ))}
            </ul>
          </Card>
        )}
      </div>
    </SlideOver>
  );
}
