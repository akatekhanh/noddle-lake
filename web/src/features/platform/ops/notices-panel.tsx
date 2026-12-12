"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, Card, ConfirmDialog, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, Select, StatusPill, Textarea, useToast, type Column } from "@/components/kit";
import type { Notice, NoticeKind } from "@/lib/api/endpoints/platform-ops";
import { formatTimestamp } from "@/lib/format";
import { useAccounts } from "../queries";
import { useNotices, usePublishNotice, useWithdrawNotice } from "../ops-queries";

const KIND_LABEL: Record<NoticeKind, string> = { announcement: "Announcement", maintenance: "Maintenance", incident: "Incident" };
const STATE_PILL: Record<Notice["state"], string> = { scheduled: "pending", active: "ready", ended: "succeeded", withdrawn: "cancelled" };
const ALL = "all";

/** Notices and banners: every account or chosen ones; shown in the account and workspace consoles. */
export function NoticesPanel() {
  const notices = useNotices();
  const accounts = useAccounts(null);
  const withdraw = useWithdrawNotice();
  const { toast } = useToast();
  const [publishing, setPublishing] = useState(false);
  const [withdrawing, setWithdrawing] = useState<Notice | null>(null);
  const names = new Map((accounts.data ?? []).map((a) => [a.id, a.name]));
  const columns: Column<Notice>[] = [
    { id: "title", header: "Notice", flex: true, cell: (r) => <span className="font-medium text-ink">{r.title}</span>, sortValue: (r) => r.title },
    { id: "kind", header: "Kind", cell: (r) => KIND_LABEL[r.kind], sortValue: (r) => r.kind },
    { id: "to", header: "To", hideBelow: "sm", cell: (r) => (r.account_ids.length === 0 ? "Every account" : r.account_ids.map((id) => names.get(id) ?? id).join(", ")) },
    { id: "state", header: "State", cell: (r) => <StatusPill status={STATE_PILL[r.state]} label={r.state[0]!.toUpperCase() + r.state.slice(1)} />, sortValue: (r) => r.state },
    { id: "starts", header: "Starts", numeric: true, hideBelow: "md", cell: (r) => formatTimestamp(r.starts_at), sortValue: (r) => r.starts_at },
    {
      id: "actions",
      header: "",
      cell: (r) =>
        r.state === "active" || r.state === "scheduled" ? (
          <div className="flex justify-end">
            <Button size="sm" onClick={() => setWithdrawing(r)}>
              Withdraw
            </Button>
          </div>
        ) : null,
    },
  ];
  return (
    <>
      <Card
        flush
        title="Notices"
        actions={
          <Button size="sm" variant="primary" icon={Plus} onClick={() => setPublishing(true)}>
            Publish notice
          </Button>
        }
      >
        <DataTable
          aria-label="Notices"
          columns={columns}
          rows={notices.data}
          rowKey={(r) => r.id}
          error={notices.error}
          onRetry={() => void notices.refetch()}
          defaultSort={{ id: "starts", desc: true }}
          empty={<EmptyState kind="no-data" title="No notices" description="Publish maintenance windows, incidents or announcements to accounts." />}
        />
      </Card>
      <PublishDialog open={publishing} onOpenChange={setPublishing} accounts={(accounts.data ?? []).map((a) => ({ value: a.id, label: a.name }))} />
      <ConfirmDialog
        open={withdrawing !== null}
        onOpenChange={(o) => (o ? undefined : setWithdrawing(null))}
        title="Withdraw notice"
        description="The banner disappears from every console."
        confirmLabel="Withdraw"
        pending={withdraw.isPending}
        error={withdraw.error}
        onConfirm={() =>
          withdrawing &&
          withdraw.mutate(withdrawing.id, {
            onSuccess: () => {
              toast({ title: "Notice withdrawn" });
              setWithdrawing(null);
            },
          })
        }
      />
    </>
  );
}

function PublishDialog({ open, onOpenChange, accounts }: { open: boolean; onOpenChange: (o: boolean) => void; accounts: { value: string; label: string }[] }) {
  const publish = usePublishNotice();
  const { toast } = useToast();
  const [kind, setKind] = useState<NoticeKind>("announcement");
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [to, setTo] = useState(ALL);
  const [hours, setHours] = useState("");
  const close = (o: boolean) => {
    if (!o) {
      setTitle("");
      setBody("");
      publish.reset();
    }
    onOpenChange(o);
  };
  const lasting = hours.trim() === "" ? null : Number(hours);
  const lastingValid = lasting === null || (Number.isFinite(lasting) && lasting > 0);
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Publish notice"
      description="Shown now as a banner in the account and workspace consoles of the accounts it is for."
      dismissible={title === "" && body === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button
            variant="primary"
            disabled={title.trim() === "" || !lastingValid}
            loading={publish.isPending}
            onClick={() =>
              publish.mutate(
                { kind, title: title.trim(), body: body.trim(), account_ids: to === ALL ? [] : [to], ends_at: lasting === null ? undefined : Date.now() + lasting * 3_600_000 },
                {
                  onSuccess: () => {
                    toast({ title: "Notice published" });
                    close(false);
                  },
                },
              )
            }
          >
            Publish
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {publish.error ? <ErrorBanner error={publish.error} /> : null}
        <Field id="notice-kind" label="Kind">
          <Select
            id="notice-kind"
            aria-label="Kind"
            value={kind}
            onValueChange={(v) => setKind(v as NoticeKind)}
            options={(Object.keys(KIND_LABEL) as NoticeKind[]).map((k) => ({ value: k, label: KIND_LABEL[k] }))}
          />
        </Field>
        <Field id="notice-to" label="To">
          <Select id="notice-to" aria-label="To" value={to} onValueChange={setTo} options={[{ value: ALL, label: "Every account" }, ...accounts]} />
        </Field>
        <Field id="notice-title" label="Title">
          <Input id="notice-title" maxLength={120} value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field id="notice-body" label="Details" hint="Optional.">
          <Textarea id="notice-body" rows={3} maxLength={2000} value={body} onChange={(e) => setBody(e.target.value)} />
        </Field>
        <Field id="notice-hours" label="Ends after (hours)" hint="Empty: until withdrawn.">
          <Input id="notice-hours" type="number" min={1} value={hours} onChange={(e) => setHours(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}
