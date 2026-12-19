import { useQuery } from "@tanstack/react-query";
import { useMetastoreStanding } from "@/features/permissions/metastore-admin";
import { getMetastore, getMetastoreSummary } from "@/lib/api/endpoints/metastores";
import { useIsAccountAdmin } from "@/lib/api/queries";

/**
 * The metastore behind this workspace: its id and name for any caller
 * (getMetastoreSummary), its record for account admins (getMetastore), and
 * the caller's standing on it (effective permissions). `checking` covers
 * the summary and the standing: true until both have answered (or failed).
 */
export function useWorkspaceMetastore() {
  const summary = useQuery({ queryKey: ["metastore-summary"], queryFn: getMetastoreSummary, staleTime: 5 * 60_000 });
  const admin = useIsAccountAdmin();
  const id = summary.data?.metastore_id ?? null;
  const detail = useQuery({
    queryKey: ["metastores", id ?? ""],
    queryFn: () => getMetastore(id!),
    enabled: Boolean(admin.data && id),
    retry: false,
  });
  const owner = detail.data?.owner ?? null;
  const standing = useMetastoreStanding(id, owner);
  return { summary, detail, id, owner, isAccountAdmin: admin.data === true, ...standing, checking: summary.isPending || standing.checking };
}
