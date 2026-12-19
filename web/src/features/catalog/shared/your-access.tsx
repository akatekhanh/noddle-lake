"use client";

import { Chip } from "@/components/kit";
import { AccessChips } from "@/components/patterns";
import { cuePrivileges } from "@/features/permissions/access";
import type { Access } from "@/features/permissions/use-access";

/**
 * "Your access" cue of a catalog, schema, table, volume, function or model page: the privileges the
 * caller effectively holds, "Browse only" or "No data access"
 * (architecture.yaml#web_app.access_cues).
 */
export function YourAccess({ access }: { access: Access }) {
  return (
    <AccessChips
      standing={access.standing}
      privileges={cuePrivileges(access)}
      loading={access.loading}
      extra={access.owner ? <Chip tone="outline">owner</Chip> : null}
    />
  );
}

/** As an inline header fact: "Your access <chips>". */
export function YourAccessFact({ access }: { access: Access }) {
  return (
    <span className="inline-flex items-center gap-1.5">
      Your access <YourAccess access={access} />
    </span>
  );
}
