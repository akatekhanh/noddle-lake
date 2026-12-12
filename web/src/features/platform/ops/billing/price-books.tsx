"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, DataTable, Dialog, EmptyState, ErrorBanner, Field, Input, Select, SlideOver, Textarea, useToast, type Column } from "@/components/kit";
import { PLAN_LABEL, dayLabel, formatMoney, parsePrice } from "@/features/billing/ledger/money";
import { METER_LABEL } from "@/features/billing/usage-view";
import { MODE_LABEL } from "@/features/tenancy/labels";
import type { PriceEntry, PriceVersion } from "@/lib/api/endpoints/billing-ledger";
import { formatTimestamp } from "@/lib/format";
import { useUrlState } from "@/lib/url-state";
import { useCreatePriceVersion, usePriceBooks } from "./queries";

// Versioned price books (ADR-034): a version is never edited; a new one
// takes effect from a future hour, so a rated hour keeps its price.

const HOUR_MS = 3_600_000;

const columns: Column<PriceVersion>[] = [
  {
    id: "book",
    header: "Book",
    flex: true,
    cell: (v) => (
      <div className="flex flex-col">
        <span className="font-mono text-xs">{v.book}</span>
        <span className="text-xs text-muted">{v.note || PLAN_LABEL[v.plan]}</span>
      </div>
    ),
    sortValue: (v) => `${v.book}:${v.mode}:${String(v.version).padStart(6, "0")}`,
  },
  { id: "mode", header: "Mode", cell: (v) => MODE_LABEL[v.mode] ?? v.mode, sortValue: (v) => v.mode },
  { id: "version", header: "Version", numeric: true, cell: (v) => `v${v.version}`, sortValue: (v) => v.version },
  { id: "from", header: "In force from", hideBelow: "sm", cell: (v) => formatTimestamp(v.effective_from), sortValue: (v) => v.effective_from },
  { id: "entries", header: "Prices", numeric: true, hideBelow: "md", cell: (v) => String(v.entries.length) },
];

function entryLabel(e: PriceEntry): string {
  const keys = Object.entries(e.keys ?? {}).map(([k, v]) => `${k}=${v}`);
  return [METER_LABEL[e.meter] ?? e.meter, ...keys].join(" - ");
}

function VersionPanel({ version, onClose }: { version: PriceVersion | null; onClose: () => void }) {
  return (
    <SlideOver open={version !== null} onOpenChange={(o) => (o ? undefined : onClose())} title={version ? `${version.book} v${version.version}` : "Price version"}>
      {version ? (
        <div className="flex flex-col gap-3 text-[13px]">
          <p className="text-muted">
            {PLAN_LABEL[version.plan]}, {MODE_LABEL[version.mode]}, {version.currency.toUpperCase()}, from {formatTimestamp(version.effective_from)} by {version.created_by}.
          </p>
          <ul className="flex flex-col gap-1">
            {version.entries.map((e) => (
              <li key={entryLabel(e)} className="flex justify-between gap-3">
                <span>{entryLabel(e)}</span>
                <span className="tabular-nums">{formatMoney(e.unit_price_micros, version.currency, true)}</span>
              </li>
            ))}
            {version.monthly_fees.map((f) => (
              <li key={f.code} className="flex justify-between gap-3">
                <span>Monthly fee: {f.description || f.code}</span>
                <span className="tabular-nums">{formatMoney(f.amount_micros, version.currency)}</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </SlideOver>
  );
}

/** The latest version of each (book, mode): the base a new version starts from. */
function latest(versions: PriceVersion[]): PriceVersion[] {
  const byKey = new Map<string, PriceVersion>();
  for (const v of versions) {
    const key = `${v.book}:${v.mode}`;
    const seen = byKey.get(key);
    if (!seen || seen.version < v.version) byKey.set(key, v);
  }
  return [...byKey.values()].sort((a, b) => `${a.book}:${a.mode}`.localeCompare(`${b.book}:${b.mode}`));
}

function NewVersionDialog({ bases, onClose }: { bases: PriceVersion[]; onClose: () => void }) {
  const create = useCreatePriceVersion();
  const { toast } = useToast();
  const [baseId, setBaseId] = useState(bases[0]?.id ?? "");
  const base = bases.find((b) => b.id === baseId) ?? bases[0];
  const [prices, setPrices] = useState<Record<string, string>>({});
  const [note, setNote] = useState("");
  const entries = base?.entries ?? [];
  const priceOf = (e: PriceEntry) => prices[entryLabel(e)] ?? (e.unit_price_micros / 1_000_000).toString();
  const parsed = entries.map((e) => ({ ...e, unit_price_micros: parsePrice(priceOf(e)) }));
  const valid = base !== undefined && parsed.every((e) => e.unit_price_micros !== null);
  const submit = () => {
    if (!base) return;
    const next = Math.ceil((Date.now() + 1) / HOUR_MS) * HOUR_MS;
    create.mutate(
      {
        book: base.book,
        plan: base.plan,
        mode: base.mode,
        currency: base.currency,
        effective_from: next,
        entries: parsed.map((e) => ({ meter: e.meter, keys: e.keys, unit_price_micros: e.unit_price_micros! })),
        monthly_fees: base.monthly_fees,
        note: note.trim(),
      },
      {
        onSuccess: (v) => {
          toast({ title: `${v.book} v${v.version} created`, description: `In force from ${formatTimestamp(v.effective_from)}.` });
          onClose();
        },
      },
    );
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => (o ? undefined : onClose())}
      title="New price version"
      description="Starts from the next hour. Past hours keep the prices they were rated with."
      dismissible={Object.keys(prices).length === 0}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" disabled={!valid} loading={create.isPending} onClick={submit}>
            Create version
          </Button>
        </>
      }
    >
      <div className="flex max-h-[60vh] flex-col gap-3 overflow-y-auto">
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <Field id="pv-base" label="Book and mode">
          <Select
            id="pv-base"
            aria-label="Book and mode"
            value={base?.id ?? ""}
            onValueChange={(v) => {
              setBaseId(v);
              setPrices({});
            }}
            options={bases.map((b) => ({ value: b.id, label: `${b.book} - ${MODE_LABEL[b.mode]} (v${b.version})` }))}
          />
        </Field>
        {entries.map((e) => (
          <Field key={entryLabel(e)} id={`pv-${entryLabel(e)}`} label={`${entryLabel(e)} (per unit)`} error={parsePrice(priceOf(e)) === null ? "A price, up to 6 decimals." : null}>
            <Input id={`pv-${entryLabel(e)}`} inputMode="decimal" value={priceOf(e)} onChange={(ev) => setPrices({ ...prices, [entryLabel(e)]: ev.target.value })} />
          </Field>
        ))}
        <Field id="pv-note" label="Note">
          <Textarea id="pv-note" rows={2} maxLength={500} value={note} onChange={(e) => setNote(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}

export function PriceBooks() {
  const books = usePriceBooks();
  const { get, patch } = useUrlState();
  const [creating, setCreating] = useState(false);
  const open = books.data?.find((v) => v.id === get("version")) ?? null;
  const bases = latest(books.data ?? []);
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-[13px] text-muted">
          {books.data?.some((v) => v.note.startsWith("Development placeholder")) ? "Development placeholder prices are seeded; they are not real prices. " : ""}
          Latest: {bases.map((b) => `${b.book}/${b.mode} v${b.version} (${dayLabel(b.effective_from)})`).join(", ") || "-"}
        </p>
        <Button icon={Plus} variant="primary" disabled={bases.length === 0} onClick={() => setCreating(true)}>
          New version
        </Button>
      </div>
      <DataTable
        aria-label="Price versions"
        columns={columns}
        rows={books.data}
        rowKey={(v) => v.id}
        error={books.error}
        onRetry={() => void books.refetch()}
        onRowClick={(v) => patch({ version: v.id }, "push")}
        defaultSort={{ id: "book", desc: false }}
        empty={<EmptyState kind="no-data" title="No price books" description="Development seeds placeholder books at start; a production platform loads reviewed ones." />}
      />
      <VersionPanel version={open} onClose={() => patch({ version: null }, "push")} />
      {creating ? <NewVersionDialog bases={bases} onClose={() => setCreating(false)} /> : null}
    </div>
  );
}
