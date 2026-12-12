"use client";

import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, SlideOver, TabPanel, Tabs } from "@/components/kit";
import type { DatabaseInstance } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { BackupsTab } from "../backups/backups-tab";
import { ChangeFeedsTab } from "../feeds/change-feeds-tab";
import { SyncedTablesTab } from "../synced/synced-tables-tab";
import { DeleteInstanceDialog } from "./delete-instance-dialog";
import { InstanceControls } from "./instance-controls";
import { InstanceFacts } from "./instance-facts";
import { InstancePermissions } from "./instance-permissions";

const TABS = ["synced", "feeds", "backups", "permissions"] as const;
type Tab = (typeof TABS)[number];

type Props = { instance: DatabaseInstance | null; onClose: () => void };

/** One instance: connect, stop / start, then synced tables, change feeds, backups and permissions in tabs (?itab=). */
export function InstanceSlideOver({ instance, onClose }: Props) {
  const { principal: me } = useSession();
  const { get, patch } = useUrlState();
  const [deleting, setDeleting] = useState(false);
  const raw = get("itab");
  const tab: Tab = raw !== null && (TABS as readonly string[]).includes(raw) ? (raw as Tab) : "synced";

  return (
    <SlideOver
      open={instance !== null}
      onOpenChange={(open) => !open && onClose()}
      title={instance?.name ?? ""}
      subtitle="Database instance"
      actions={
        instance && instance.owner === me ? (
          <Button size="sm" variant="ghost" icon={Trash2} onClick={() => setDeleting(true)}>
            Delete
          </Button>
        ) : null
      }
      expandable
    >
      {instance ? (
        <>
          <InstanceFacts instance={instance} />
          <InstanceControls instance={instance} />
          <Tabs
            aria-label="Instance sections"
            value={tab}
            onValueChange={(next) => patch({ itab: next === "synced" ? null : next }, "push")}
            items={[
              { value: "synced", label: "Synced tables" },
              { value: "feeds", label: "Change feeds" },
              { value: "backups", label: "Backups" },
              { value: "permissions", label: "Permissions" },
            ]}
          >
            <TabPanel value="synced">
              <SyncedTablesTab instance={instance} />
            </TabPanel>
            <TabPanel value="feeds">
              <ChangeFeedsTab instance={instance} />
            </TabPanel>
            <TabPanel value="backups">
              <BackupsTab instance={instance} />
            </TabPanel>
            <TabPanel value="permissions">
              <InstancePermissions instance={instance} />
            </TabPanel>
          </Tabs>
          <DeleteInstanceDialog instance={instance} open={deleting} onOpenChange={setDeleting} onDeleted={onClose} />
        </>
      ) : null}
    </SlideOver>
  );
}
