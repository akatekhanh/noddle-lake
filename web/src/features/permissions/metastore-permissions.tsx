"use client";

import { useMetastoreStanding } from "./metastore-admin";
import { PermissionsPanel } from "./permissions-panel";

type Props = { metastoreId: string; /** The metastore admin, when the caller may know it (getMetastore). */ owner?: string | null };

/**
 * Grants on a metastore (CREATE CATALOG and the other metastore
 * privileges; full_name is the metastore id). Only the metastore admin
 * grants them - there is no MANAGE on a metastore.
 */
export function MetastorePermissions({ metastoreId, owner = null }: Props) {
  const standing = useMetastoreStanding(metastoreId, owner);
  return (
    <PermissionsPanel
      type="metastore"
      fullName={metastoreId}
      owner={owner ?? undefined}
      canManage={standing.isAdmin}
      readOnlyNote={`Only the metastore admin${owner ? ` (${owner})` : ""} grants privileges on the metastore.`}
    />
  );
}
