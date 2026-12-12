"use client";

import { Library } from "lucide-react";
import { useRouter } from "next/navigation";
import { Card, DataTable, EmptyState, PageBody, PageHeader, type Column } from "@/components/kit";
import { formatCount } from "@/lib/format";
import type { MetastoreInfo } from "@/lib/api/types";
import { useMetastores } from "../queries";
import { metastoreHref } from "./paths";

const columns: Column<MetastoreInfo>[] = [
  { id: "name", header: "Name", flex: true, cell: (row) => <span className="font-medium break-words text-ink">{row.name}</span>, sortValue: (row) => row.name },
  { id: "region", header: "Region", cell: (row) => row.region ?? "-", sortValue: (row) => row.region ?? "", hideBelow: "sm" },
  { id: "admin", header: "Metastore admin", cell: (row) => <span className="break-all">{row.owner}</span>, sortValue: (row) => row.owner },
  { id: "catalogs", header: "Catalogs", numeric: true, cell: (row) => (row.catalog_count === undefined ? "-" : formatCount(row.catalog_count)), sortValue: (row) => row.catalog_count ?? 0, hideBelow: "md" },
  { id: "workspaces", header: "Workspaces", numeric: true, cell: (row) => formatCount(row.workspaces.length), sortValue: (row) => row.workspaces.length },
];

/** /account/catalog: the account's metastores, one per region (listMetastores). */
export function MetastoresPage() {
  const metastores = useMetastores();
  const router = useRouter();
  return (
    <PageBody>
      <PageHeader
        title="Catalog"
        icon={Library}
        description="The account's metastores, one per region. A metastore holds the catalogs, grants and lineage of every workspace attached to it; the catalogs themselves are browsed from a workspace."
      />
      <Card flush>
        <DataTable
          aria-label="Metastores"
          columns={columns}
          rows={metastores.data}
          rowKey={(row) => row.metastore_id}
          error={metastores.error}
          onRetry={() => void metastores.refetch()}
          onRowClick={(row) => router.push(metastoreHref(row.metastore_id))}
          defaultSort={{ id: "name", desc: false }}
          empty={<EmptyState kind="no-data" title="No metastore" description="The account's metastore is created when the account is provisioned." />}
        />
      </Card>
    </PageBody>
  );
}
