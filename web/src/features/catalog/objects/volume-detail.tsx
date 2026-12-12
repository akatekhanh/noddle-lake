"use client";

import { FolderArchive } from "lucide-react";
import { Chip, TabPanel } from "@/components/kit";
import { PermissionsPanel } from "@/features/permissions/permissions-panel";
import { fullName } from "../paths";
import { auditFacts, FactsCard } from "./facts";
import { ObjectDetailFrame } from "./object-detail-frame";
import { useVolume } from "./queries";

const TABS = ["overview", "permissions"] as const;

/** A volume: type, storage location, and grants (READ VOLUME, WRITE VOLUME, MANAGE...). */
export function VolumeDetail({ catalog, schema, volume }: { catalog: string; schema: string; volume: string }) {
  const name = fullName(catalog, schema, volume);
  const info = useVolume(name);
  const data = info.data;
  return (
    <ObjectDetailFrame
      kind="volume"
      catalog={catalog}
      schema={schema}
      name={volume}
      icon={FolderArchive}
      query={info}
      privilege="READ VOLUME (or READ METADATA), with USE SCHEMA and USE CATALOG"
      tabs={TABS}
      items={[
        { value: "overview", label: "Overview" },
        { value: "permissions", label: "Permissions" },
      ]}
      facts={data?.volume_type ? <Chip tone="outline">{data.volume_type.toLowerCase()}</Chip> : null}
    >
      <TabPanel value="overview">
        {data ? (
          <div className="flex flex-col gap-4">
            <FactsCard
              facts={[
                { label: "Full name", value: data.full_name ?? name, mono: true },
                { label: "Type", value: data.volume_type === "EXTERNAL" ? "External" : "Managed" },
                { label: "Storage location", value: data.storage_location ?? "-", mono: true },
                { label: "Owner", value: data.owner },
                ...auditFacts(data),
              ]}
            />
            <p className="text-xs text-muted">
              {data.volume_type === "EXTERNAL"
                ? "Files stay in the external location when the volume is deleted. Engines get path credentials for this location only."
                : "Files live under the schema's managed storage and are deleted with the volume."}{" "}
              Reading files needs READ VOLUME; writing them needs WRITE VOLUME.
            </p>
          </div>
        ) : null}
      </TabPanel>
      <TabPanel value="permissions">
        <PermissionsPanel type="volume" fullName={name} owner={data?.owner} />
      </TabPanel>
    </ObjectDetailFrame>
  );
}
