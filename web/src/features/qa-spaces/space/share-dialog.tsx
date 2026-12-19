"use client";

import { Dialog } from "@/components/kit";
import { ObjectPermissionsPanel } from "@/features/permissions/object";

// Share: the space's ACL over the permissions API (object_type qa-spaces),
// with the ladder CAN_VIEW < CAN_RUN < CAN_EDIT < CAN_MANAGE. Every level
// still reads data as the asker: sharing never lends the owner's grants.

export function ShareDialog({ open, onOpenChange, id, title }: { open: boolean; onOpenChange: (open: boolean) => void; id: string; title: string }) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      size="lg"
      title={`Share ${title}`}
      description="CAN_VIEW sees the space, CAN_RUN asks questions, CAN_EDIT curates it and reads feedback. Answers always run with the asker's own access."
    >
      {open ? <ObjectPermissionsPanel objectType="qa-spaces" objectId={id} objectLabel={`Q&A space ${title}`} /> : null}
    </Dialog>
  );
}
