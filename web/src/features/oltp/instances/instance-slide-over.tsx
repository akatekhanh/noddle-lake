"use client";

import { Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, SlideOver, TabPanel, Tabs } from "@/components/kit";
import type { DatabaseInstance } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { useUrlState } from "@/lib/url-state";
import { ChangeFeedsTab } from "../feeds/change-feeds-tab";
import { SyncedTablesTab } from "../synced/synced-tables-tab";
import { DeleteInstanceDialog } from "./delete-instance-dialog";
import { InstanceFacts } from "./instance-facts";
import { InstancePermissions } from "./instance-permissions";

const TABS = ["synced", "feeds", "permissions"] as const;
type Tab = (typeof TABS)[number];

type Props = { instance: DatabaseInstance | null; onClose: () => void };

/** One instance: synced tables, change feeds and permissions in tabs (?itab=). */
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
          <Tabs
            aria-label="Instance sections"
            value={tab}
            onValueChange={(next) => patch({ itab: next === "synced" ? null : next }, "push")}
            items={[
              { value: "synced", label: "Synced tables" },
              { value: "feeds", label: "Change feeds" },
              { value: "permissions", label: "Permissions" },
            ]}
          >
            <TabPanel value="synced">
              <SyncedTablesTab instance={instance} />
            </TabPanel>
            <TabPanel value="feeds">
              <ChangeFeedsTab instance={instance} />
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
