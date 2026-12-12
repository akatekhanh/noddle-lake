"use client";

import { ArrowRight, Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, Select, StatusPill, Textarea, useToast, type Column } from "@/components/kit";
import type { Fleet, Release } from "@/lib/api/endpoints/platform-ops";
import { formatTimestamp } from "@/lib/format";
import { useCreateRelease, usePromoteRelease } from "../ops-queries";

const RING_PILL: Record<Release["ring"], { status: string; label: string }> = {
  created: { status: "pending", label: "Created" },
  canary: { status: "running", label: "Canary" },
  general: { status: "ready", label: "General" },
};
const NEXT: Record<Release["ring"], "canary" | "general" | null> = { created: "canary", canary: "general", general: null };
const VERSION = /^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$/;

type Props = { fleet: Fleet | undefined; error: unknown; onRetry: () => void };

/** Release records by channel; each one moves a ring at a time (created, canary, general). */
export function FleetReleases({ fleet, error, onRetry }: Props) {
  const promote = usePromoteRelease();
  const { toast } = useToast();
  const [creating, setCreating] = useState(false);
  const [promoting, setPromoting] = useState<Release | null>(null);
  const columns: Column<Release>[] = [
    { id: "version", header: "Version", cell: (r) => <span className="font-mono text-xs">{r.version}</span>, sortValue: (r) => r.version },
    { id: "channel", header: "Channel", cell: (r) => (r.channel === "stable" ? "Stable" : "Preview"), sortValue: (r) => r.channel },
    { id: "ring", header: "Ring", cell: (r) => <StatusPill status={RING_PILL[r.ring].status} label={RING_PILL[r.ring].label} />, sortValue: (r) => r.ring },
    { id: "notes", header: "Notes", flex: true, hideBelow: "sm", cell: (r) => r.notes || "-" },
    { id: "updated", header: "Updated", numeric: true, hideBelow: "md", cell: (r) => formatTimestamp(r.updated_at), sortValue: (r) => r.updated_at },
    {
      id: "actions",
      header: "",
      cell: (r) =>
        NEXT[r.ring] ? (
          <div className="flex justify-end">
            <Button size="sm" icon={ArrowRight} onClick={() => setPromoting(r)}>
              To {NEXT[r.ring]}
            </Button>
          </div>
        ) : null,
    },
  ];
  const next = promoting ? NEXT[promoting.ring] : null;
  return (
    <>
      <Card
        flush
        title="Releases"
        description="Canary accounts take a release at canary; everyone else at general, inside their maintenance window."
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setCreating(true)}>
            New release
          </Button>
        }
      >
        <DataTable
          aria-label="Releases"
          columns={columns}
          rows={fleet?.releases}
          rowKey={(r) => r.id}
          error={error}
          onRetry={onRetry}
          defaultSort={{ id: "updated", desc: true }}
          empty={<EmptyState kind="no-data" title="No releases" description="Record a release, then promote it to canary and general." />}
        />
      </Card>
      <CreateReleaseDialog open={creating} onOpenChange={setCreating} />
      {promoting && next ? (
        <ConfirmDialog
          open
          onOpenChange={(o) => (o ? undefined : setPromoting(null))}
          title={`Promote ${promoting.version} to ${next}`}
          tone="default"
          confirmLabel="Promote"
          description={next === "canary" ? "Canary accounts on this channel take it in their next maintenance window." : "Every account on this channel takes it in its next maintenance window."}
          pending={promote.isPending}
          error={promote.error}
          onConfirm={() =>
            promote.mutate(
              { id: promoting.id, ring: next },
              {
                onSuccess: () => {
                  toast({ title: `Release ${promoting.version} at ${next}` });
                  setPromoting(null);
                },
              },
            )
          }
        />
      ) : null}
    </>
  );
}

function CreateReleaseDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const create = useCreateRelease();
  const [version, setVersion] = useState("");
  const [channel, setChannel] = useState<"stable" | "preview">("stable");
  const [notes, setNotes] = useState("");
  const close = (o: boolean) => {
    if (!o) {
      setVersion("");
      setNotes("");
      create.reset();
    }
    onOpenChange(o);
  };
  const invalid = version !== "" && !VERSION.test(version.trim());
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="New release"
      dismissible={version === "" && notes === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button
            variant="primary"
            disabled={version.trim() === "" || invalid}
            loading={create.isPending}
            onClick={() => create.mutate({ version: version.trim(), channel, notes: notes.trim() }, { onSuccess: () => close(false) })}
          >
            Create
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <Field id="release-version" label="Version" hint="Semantic version, e.g. 1.4.0." error={invalid ? "Not a semantic version." : null}>
          <Input id="release-version" className="font-mono" value={version} onChange={(e) => setVersion(e.target.value)} />
        </Field>
        <Field id="release-channel" label="Channel">
          <Select
            id="release-channel"
            aria-label="Channel"
            value={channel}
            onValueChange={(v) => setChannel(v === "preview" ? "preview" : "stable")}
            options={[
              { value: "stable", label: "Stable" },
              { value: "preview", label: "Preview" },
            ]}
          />
        </Field>
        <Field id="release-notes" label="Notes" hint="Optional.">
          <Textarea id="release-notes" rows={3} maxLength={2000} value={notes} onChange={(e) => setNotes(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}
