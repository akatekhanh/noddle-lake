"use client";

import { TabPanel, Tabs } from "@/components/kit";
import { useUrlState } from "@/lib/url-state";
import { ConnectionsList, ExternalLocationsList, ITEM_PARAM, ServiceCredentialsList, StorageCredentialsList } from "./external-lists";
import { ExternalSlideOver } from "./external-slide-over";
import type { AttachedWorkspace, ExternalKind } from "./queries";

const SECTIONS: { value: ExternalKind; label: string }[] = [
  { value: "storage_credential", label: "Storage credentials" },
  { value: "external_location", label: "External locations" },
  { value: "connection", label: "Connections" },
  { value: "service_credential", label: "Service credentials" },
];

/** ?section= picks the kind (default storage credentials); ?item= opens one in a slide-over. */
export const SECTION_PARAM = "section";

/**
 * The metastore's external data (phase 9): storage credentials, external
 * locations, connections and service credentials - list, create, open one
 * for its facts and grants, delete.
 */
export function ExternalDataPanel({ workspaces }: { workspaces: AttachedWorkspace[] }) {
  const { get, patch } = useUrlState();
  const raw = get(SECTION_PARAM);
  const section = SECTIONS.find((s) => s.value === raw)?.value ?? "storage_credential";
  return (
    <div className="flex flex-col gap-3">
      <p className="text-xs text-muted">
        Data outside the metastore&apos;s storage root: credentials that reach it, the locations they cover, connections to other systems and
        credentials for cloud services. Everything here is a securable with its own grants.
      </p>
      <Tabs
        aria-label="External data sections"
        value={section}
        onValueChange={(next) => patch({ [SECTION_PARAM]: next === "storage_credential" ? null : next, [ITEM_PARAM]: null, q: null }, "push")}
        items={SECTIONS}
      >
        <TabPanel value="storage_credential">
          <StorageCredentialsList />
        </TabPanel>
        <TabPanel value="external_location">
          <ExternalLocationsList />
        </TabPanel>
        <TabPanel value="connection">
          <ConnectionsList attached={workspaces} />
        </TabPanel>
        <TabPanel value="service_credential">
          <ServiceCredentialsList />
        </TabPanel>
      </Tabs>
      <ExternalSlideOver
        key={section}
        kind={section}
        name={get(ITEM_PARAM)}
        onClose={() => patch({ [ITEM_PARAM]: null, drawer: null, who: null })}
        attached={workspaces}
      />
    </div>
  );
}
