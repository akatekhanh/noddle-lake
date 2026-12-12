"use client";

import { Folder } from "lucide-react";
import Link from "next/link";
import { PageHeader, Skeleton, TabPanel, Tabs } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { formatTimestamp } from "@/lib/format";
import { fullName } from "../paths";
import { useCatalogHref } from "../use-catalog-href";
import { useSchema } from "../queries";
import { SYSTEM_GRANTABLE, SystemCatalogNote, SystemChip, useIsSystemCatalog } from "../system/system-catalog";
import { DetailsList } from "../shared/details-list";
import { QueryFailure } from "../shared/query-state";
import { useDetailTab } from "../shared/use-detail-tab";
import { FunctionsList, ModelsList, VolumesList } from "../objects/object-lists";
import { TablesList } from "./tables-list";

const TABS = ["tables", "volumes", "functions", "models", "details", "permissions"] as const;

export function SchemaDetail({ catalog, schema }: { catalog: string; schema: string }) {
  const info = useSchema(catalog, schema);
  const [tab, setTab] = useDetailTab(TABS, "tables");
  const name = fullName(catalog, schema);
  const catalogHref = useCatalogHref();
  const system = useIsSystemCatalog(catalog);
  const eyebrow = (
    <>
      Schema in{" "}
      <Link href={catalogHref(catalog)} className="underline decoration-border underline-offset-2 hover:decoration-accent">
        {catalog}
      </Link>
    </>
  );

  if (info.isError) {
    return (
      <>
        <PageHeader title={schema} icon={Folder} eyebrow={eyebrow} />
        <QueryFailure error={info.error} onRetry={() => void info.refetch()} what="schema" privilege="USE SCHEMA and USE CATALOG" />
      </>
    );
  }

  const data = info.data;
  return (
    <>
      <PageHeader
        title={schema}
        icon={Folder}
        eyebrow={eyebrow}
        description={data?.comment}
        facts={
          data ? (
            <>
              <span>
                Owner <span className="font-medium text-ink">{data.owner}</span>
              </span>
              {system ? <SystemChip /> : null}
            </>
          ) : (
            <Skeleton className="h-4 w-32" />
          )
        }
      />
      {system ? <SystemCatalogNote /> : null}
      <Tabs
        aria-label="Schema sections"
        value={tab}
        onValueChange={setTab}
        items={[
          { value: "tables", label: "Tables" },
          { value: "volumes", label: "Volumes" },
          { value: "functions", label: "Functions" },
          { value: "models", label: "Models" },
          { value: "details", label: "Details" },
          { value: "permissions", label: "Permissions" },
        ]}
      >
        <TabPanel value="tables">
          <TablesList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="volumes">
          <VolumesList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="functions">
          <FunctionsList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="models">
          <ModelsList catalog={catalog} schema={schema} />
        </TabPanel>
        <TabPanel value="details">
          {data ? (
            <DetailsList
              properties={data.properties}
              items={[
                { label: "Full name", value: data.full_name, mono: true },
                { label: "Owner", value: data.owner },
                { label: "Created", value: `${formatTimestamp(data.created_at)} by ${data.created_by ?? "-"}` },
                { label: "Updated", value: data.updated_at ? `${formatTimestamp(data.updated_at)} by ${data.updated_by ?? "-"}` : "-" },
                { label: "Schema id", value: data.schema_id, mono: true },
              ]}
            />
          ) : (
            <Skeleton className="h-40 w-full" />
          )}
        </TabPanel>
        <TabPanel value="permissions">
          <PermissionsPanel type="schema" fullName={name} owner={data?.owner} grantable={system ? SYSTEM_GRANTABLE : undefined} />
        </TabPanel>
      </Tabs>
    </>
  );
}
