"use client";

import { SquareFunction } from "lucide-react";
import { Card, TabPanel } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { fullName } from "../paths";
import { auditFacts, FactsCard } from "./facts";
import { signature } from "./format";
import { ObjectDetailFrame } from "./object-detail-frame";
import { useFunction } from "./queries";

const TABS = ["overview", "permissions"] as const;

/** A SQL function: signature, definition, and grants (EXECUTE). */
export function FunctionDetail({ catalog, schema, fn }: { catalog: string; schema: string; fn: string }) {
  const name = fullName(catalog, schema, fn);
  const info = useFunction(name);
  const data = info.data;
  return (
    <ObjectDetailFrame
      kind="function"
      catalog={catalog}
      schema={schema}
      name={fn}
      icon={SquareFunction}
      query={info}
      privilege="EXECUTE (or READ METADATA), with USE SCHEMA and USE CATALOG"
      tabs={TABS}
      items={[
        { value: "overview", label: "Overview" },
        { value: "permissions", label: "Permissions" },
      ]}
    >
      <TabPanel value="overview">
        {data ? (
          <div className="flex flex-col gap-4">
            <Card title="Signature">
              <pre className="overflow-x-auto font-mono text-xs leading-5 whitespace-pre-wrap text-ink">{signature(data)}</pre>
            </Card>
            <Card title="Definition" description={`Language ${data.routine_body ?? "SQL"}. Calling it needs EXECUTE on the function.`}>
              <div className="overflow-x-auto rounded-md border border-border bg-subtle">
                <pre className="p-3 font-mono text-xs leading-5 whitespace-pre-wrap text-ink">{data.routine_definition ?? "-"}</pre>
              </div>
            </Card>
            <FactsCard
              facts={[
                { label: "Full name", value: data.full_name ?? name, mono: true },
                { label: "Returns", value: data.data_type ?? "-", mono: true },
                { label: "Owner", value: data.owner },
                ...auditFacts(data),
              ]}
            />
          </div>
        ) : null}
      </TabPanel>
      <TabPanel value="permissions">
        <PermissionsPanel type="function" fullName={name} owner={data?.owner} />
      </TabPanel>
    </ObjectDetailFrame>
  );
}
