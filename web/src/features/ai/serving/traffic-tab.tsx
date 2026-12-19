"use client";

import { ArrowDown, ArrowUp, Plus, Shuffle, Split, X } from "lucide-react";
import { useState } from "react";
import { Button, Card, cn, ErrorBanner, Input, Select, useToast } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { useUpdateServingConfig } from "../queries";
import { describeEntity, MANAGE_REASON } from "./model";
import { ReadOnlyNote } from "./read-only-note";
import {
  evenShares,
  fallbackCandidates,
  hasTrafficErrors,
  MAX_FALLBACK,
  moveItem,
  shareOf,
  shareTotal,
  trafficDraft,
  validateTraffic,
  withTraffic,
  type TrafficDraft,
} from "./traffic-form";

// One tone per served entity in the split bar, from the accent token only.
const TONES = ["bg-accent", "bg-accent/65", "bg-accent/40", "bg-accent-strong", "bg-accent/25", "bg-ink/70"];

function tone(i: number): string {
  return TONES[i % TONES.length]!;
}

/**
 * Traffic and fallback of one endpoint: the weighted split across served
 * entities (whole percentages summing to 100, drawn as a bar) and the
 * ordered fallback list tried when the picked entity answers 429 or 5xx or
 * is unreachable. Read-only below CAN_MANAGE; saving sends the whole config.
 */
export function TrafficTab({ endpoint, canManage }: { endpoint: ServingEndpoint; canManage: boolean }) {
  return <TrafficForm key={JSON.stringify(endpoint.config)} endpoint={endpoint} canManage={canManage} />;
}

function TrafficForm({ endpoint, canManage }: { endpoint: ServingEndpoint; canManage: boolean }) {
  const entities = endpoint.config.served_entities;
  const names = entities.map((e) => e.name);
  const [draft, setDraft] = useState<TrafficDraft>(() => trafficDraft(endpoint.config));
  const [touched, setTouched] = useState(false);
  const [adding, setAdding] = useState("");
  const update = useUpdateServingConfig(endpoint.name);
  const { toast } = useToast();
  const errors = validateTraffic(draft, names);
  const shown = touched ? errors : { shares: {} as Record<string, string> };
  const readOnly = !canManage;
  const total = shareTotal(draft, names);
  const candidates = fallbackCandidates(names, draft.fallback);
  const pick = candidates.includes(adding) ? adding : (candidates[0] ?? "");
  const entityLabel = (name: string) => {
    const entity = entities.find((e) => e.name === name);
    return entity ? describeEntity(entity) : "not served";
  };

  const save = () => {
    setTouched(true);
    if (hasTrafficErrors(errors)) return;
    update.mutate(withTraffic(endpoint.config, draft), { onSuccess: () => toast({ title: `Traffic of ${endpoint.name} saved.` }) });
  };

  return (
    <form
      className="flex flex-col gap-4"
      aria-label="Traffic and fallback"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
    >
      {readOnly ? <ReadOnlyNote what="the split and fallback" /> : null}
      <Card
        title="Traffic split"
        icon={Split}
        count={entities.length}
        description="Each call goes to one served entity, picked by these weights."
        actions={
          <Button size="sm" icon={Shuffle} disabled={readOnly || names.length < 2} onClick={() => setDraft((d) => ({ ...d, shares: evenShares(names) }))}>
            Split evenly
          </Button>
        }
      >
        <div className="flex flex-col gap-3">
          <div role="img" aria-label={`Traffic split: ${names.map((n) => `${n} ${shareOf(draft, n)}%`).join(", ")}`} className="flex h-3 w-full gap-0.5 overflow-hidden rounded-full bg-subtle">
            {names.map((name, i) =>
              shareOf(draft, name) > 0 ? <span key={name} className={cn("h-full first:rounded-l-full last:rounded-r-full", tone(i))} style={{ width: `${Math.min(shareOf(draft, name), 100)}%` }} /> : null,
            )}
          </div>
          <ul aria-label="Served entity weights" className="flex flex-col divide-y divide-border">
            {entities.map((entity, i) => (
              <li key={entity.name} className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2">
                <span aria-hidden className={cn("size-2.5 shrink-0 rounded-full", tone(i))} />
                <span className="min-w-0 flex-1">
                  <span className="block text-[13px] font-medium break-all text-ink">{entity.name}</span>
                  <span className="block font-mono text-xs break-all text-muted">{describeEntity(entity)}</span>
                </span>
                <span className="flex items-center gap-1.5">
                  <Input
                    aria-label={`${entity.name} traffic`}
                    className="w-20 text-right"
                    inputMode="numeric"
                    disabled={readOnly}
                    value={draft.shares[entity.name] ?? ""}
                    aria-invalid={shown.shares[entity.name] ? true : undefined}
                    onChange={(e) => setDraft((d) => ({ ...d, shares: { ...d.shares, [entity.name]: e.target.value } }))}
                  />
                  <span className="text-xs text-muted">%</span>
                </span>
                {shown.shares[entity.name] ? (
                  <p role="alert" className="w-full text-right text-xs text-destructive">
                    {shown.shares[entity.name]}
                  </p>
                ) : null}
              </li>
            ))}
          </ul>
          <p className={cn("text-right text-xs", total === 100 ? "text-muted" : "font-medium text-foreground")}>Total {total}%</p>
          {shown.total ? (
            <p role="alert" className="text-right text-xs text-destructive">
              {shown.total}
            </p>
          ) : null}
        </div>
      </Card>
      <Card
        title="Fallback"
        icon={Shuffle}
        count={draft.fallback.length}
        description={`Tried in this order when the picked entity answers 429 or 5xx or cannot be reached. The entity that answered is in the x-lake-served-entity response header and in usage. Up to ${MAX_FALLBACK}.`}
      >
        <div className="flex flex-col gap-3">
          {draft.fallback.length === 0 ? (
            <p className="text-xs text-muted">No fallback: when the picked entity fails, the caller gets its error.</p>
          ) : (
            <ol aria-label="Fallback order" className="flex flex-col divide-y divide-border">
              {draft.fallback.map((name, i) => (
                <li key={name} className="flex items-center gap-3 py-1.5">
                  <span className="w-5 text-right text-xs text-muted tabular-nums">{i + 1}.</span>
                  <span className="min-w-0 flex-1">
                    <span className="block text-[13px] font-medium break-all text-ink">{name}</span>
                    <span className="block font-mono text-xs break-all text-muted">{entityLabel(name)}</span>
                  </span>
                  <span className="flex items-center gap-0.5">
                    <Button variant="ghost" size="sm" icon={ArrowUp} iconOnly aria-label={`Move ${name} up`} disabled={readOnly || i === 0} onClick={() => setDraft((d) => ({ ...d, fallback: moveItem(d.fallback, i, -1) }))} />
                    <Button
                      variant="ghost"
                      size="sm"
                      icon={ArrowDown}
                      iconOnly
                      aria-label={`Move ${name} down`}
                      disabled={readOnly || i === draft.fallback.length - 1}
                      onClick={() => setDraft((d) => ({ ...d, fallback: moveItem(d.fallback, i, 1) }))}
                    />
                    <Button variant="ghost" size="sm" icon={X} iconOnly aria-label={`Remove ${name} from fallback`} disabled={readOnly} onClick={() => setDraft((d) => ({ ...d, fallback: d.fallback.filter((n) => n !== name) }))} />
                  </span>
                </li>
              ))}
            </ol>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <Select
              aria-label="Fallback entity to add"
              className="sm:w-64"
              disabled={readOnly || candidates.length === 0 || draft.fallback.length >= MAX_FALLBACK}
              value={pick}
              placeholder={candidates.length === 0 ? "Every entity is listed" : "Pick a served entity"}
              onValueChange={setAdding}
              options={candidates.map((name) => ({ value: name, label: name }))}
            />
            <Button
              size="sm"
              icon={Plus}
              disabled={readOnly || pick === "" || draft.fallback.length >= MAX_FALLBACK}
              onClick={() => {
                setDraft((d) => ({ ...d, fallback: [...d.fallback, pick] }));
                setAdding("");
              }}
            >
              Add to fallback
            </Button>
          </div>
          {shown.fallback ? (
            <p role="alert" className="text-xs text-destructive">
              {shown.fallback}
            </p>
          ) : null}
        </div>
      </Card>
      {update.error ? <ErrorBanner error={update.error} /> : null}
      <div className="flex justify-end gap-2">
        {readOnly ? null : <Button onClick={() => setDraft(trafficDraft(endpoint.config))}>Reset</Button>}
        <GatedButton allowed={canManage} reason={MANAGE_REASON} type="submit" variant="primary" loading={update.isPending}>
          Save traffic
        </GatedButton>
      </div>
    </form>
  );
}
