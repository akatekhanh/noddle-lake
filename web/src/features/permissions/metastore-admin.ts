import { useCurrentPrincipal } from "@/lib/api/queries";
import { useSession } from "@/lib/session/session-context";
import { useEffectivePermissions } from "./queries";
import { holdsPrivilege } from "./privileges";

/**
 * The caller's standing on a metastore (business-spec actors.metastore_admin):
 * the metastore admin grants its privileges; there is no MANAGE on a
 * metastore. Admin when an effective privilege comes from METASTORE_ADMIN,
 * or when `owner` (if known) is the caller or one of the caller's groups.
 * `known` is false until the effective permissions load; the server checks
 * every call regardless. `checking` is true while that answer is pending
 * (never for an unknown metastore id or a failed call).
 */
export function useMetastoreStanding(metastoreId: string | null, owner: string | null = null) {
  const { principal } = useSession();
  const groups = useCurrentPrincipal((me) => me.groups ?? []);
  const effective = useEffectivePermissions("metastore", metastoreId ?? "", "", metastoreId !== null);
  const viaSource = effective.data?.privileges.some((p) => p.sources.some((s) => s.kind === "METASTORE_ADMIN")) ?? false;
  const viaOwner = owner !== null && (owner === principal || (groups.data ?? []).includes(owner));
  return {
    known: effective.isSuccess,
    checking: metastoreId !== null && effective.isPending,
    isAdmin: viaSource || viaOwner,
    canCreateCatalog: holdsPrivilege(effective.data, "CREATE CATALOG"),
  };
}
