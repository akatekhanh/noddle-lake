"use client";

import type { SecurableType } from "@/lib/api/types";
import { askLine, deriveAccess, missingReason, securableLabel, servesEffective, type AccessFacts } from "./access";
import { canonicalPrivilege } from "./privileges";
import { useEffectivePermissions } from "./queries";

export type Access = AccessFacts & {
  /** Effective permissions are still loading. */
  loading: boolean;
  /** The effective-permissions call failed (NOT_FOUND: the caller may not see the object). */
  error: unknown;
  /** Whether the caller effectively holds a privilege ("SELECT", "use_schema"...). */
  holds: (privilege: string) => boolean;
  /** Human reason a privilege is missing, null when held - feed it to GatedButton's `reason`. */
  missing: (privilege: string) => string | null;
  /** "Ask its owner <owner> or a catalog admin." */
  ask: string;
};

type Options = {
  /** The object's owner (from its getX answer), named in the ask line. */
  owner?: string;
  /** The object's browse_only flag, when already loaded (lists, getTable). */
  browseOnly?: boolean;
  /** false skips the effective-permissions call (lists: rely on browse_only). Default true. */
  enabled?: boolean;
};

/**
 * The caller's access to one securable, for permission cues
 * (architecture.yaml#web_app.access_cues): which actions to enable, the
 * "Your access" chips, and the reason to show on a disabled action. Built on
 * useEffectivePermissions (react-query cached per securable, so several
 * components on one page share one call). Use it on detail pages and in
 * the SQL editor for the object at hand; in lists pass `enabled: false` and
 * rely on each row's browse_only flag. The server checks every call anyway.
 *
 * Types getEffectivePermissions does not serve (credentials, locations,
 * connections) answer `known: false`; gate their actions on the parent's
 * access instead. A model version asks about its registered model.
 *
 * @example
 * const access = useAccess("table", "demo.sales.orders", { owner: table.owner });
 * <GatedButton allowed={access.can.select} reason={access.missing("SELECT") ?? ""}>Query</GatedButton>
 * {access.browseOnly ? <Chip>Browse only</Chip> : null}
 */
export function useAccess(type: SecurableType, fullName: string, options: Options = {}): Access {
  const { owner, browseOnly, enabled = true } = options;
  const served = servesEffective(type) && fullName !== "";
  const effective = useEffectivePermissions(type, fullName, "", enabled && served);
  const facts = deriveAccess({ type, fullName, effective: effective.data, browseOnly });
  const missing = (privilege: string) => {
    if (!facts.known && effective.isError && !facts.browseOnly) {
      return `Could not check your ${canonicalPrivilege(privilege)} on ${securableLabel(type, fullName)}.`;
    }
    return missingReason(facts, privilege);
  };
  return {
    ...facts,
    loading: enabled && served && effective.isPending,
    error: effective.error,
    holds: (privilege) => facts.privileges.has(canonicalPrivilege(privilege)),
    missing,
    ask: askLine(owner, type),
  };
}
