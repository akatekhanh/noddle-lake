"use client";

import { Dialog } from "@/components/kit";
import { ObjectPermissionsPanel } from "@/features/permissions/object";

// Share: the dashboard's ACL over the permissions API (object_type
// dashboards), with the ladder CAN_VIEW < CAN_RUN < CAN_EDIT < CAN_MANAGE.
// Every level still reads data as the viewer: sharing never lends the
// owner's grants.

export function ShareDialog({ open, onOpenChange, id, title }: { open: boolean; onOpenChange: (open: boolean) => void; id: string; title: string }) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      size="lg"
      title={`Share ${title}`}
      description="Viewers see the published version and run its queries with their own access; editors change and publish the draft."
    >
      {open ? <ObjectPermissionsPanel objectType="dashboards" objectId={id} objectLabel={`dashboard ${title}`} /> : null}
    </Dialog>
  );
}
