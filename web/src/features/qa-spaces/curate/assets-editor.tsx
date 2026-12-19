"use client";

import { Plus, Trash2 } from "lucide-react";
import { useState } from "react";
import { Button, EmptyState, Field, Input, Select } from "@/components/kit";
import { ObjectIcon } from "@/components/patterns";
import type { QaAsset, QaAssetType } from "../api";
import { FULL_NAME } from "../model";

// The space's data: tables, views and metric views by full name (at most
// 30). Answers are grounded only in the ones the asker may browse.

const TYPES: { value: QaAssetType; label: string }[] = [
  { value: "table", label: "Table" },
  { value: "view", label: "View" },
  { value: "metric_view", label: "Metric view" },
];
const MAX_ASSETS = 30;

export function AssetsEditor({ assets, onChange, readOnly = false }: { assets: QaAsset[]; onChange: (assets: QaAsset[]) => void; readOnly?: boolean }) {
  const [type, setType] = useState<QaAssetType>("table");
  const [name, setName] = useState("");
  const trimmed = name.trim();
  const duplicate = assets.some((a) => a.full_name === trimmed);
  const invalid = trimmed !== "" && !FULL_NAME.test(trimmed);
  const add = () => {
    if (!trimmed || invalid || duplicate || assets.length >= MAX_ASSETS) return;
    onChange([...assets, { type, full_name: trimmed }]);
    setName("");
  };
  return (
    <div className="flex flex-col gap-3">
      {assets.length === 0 ? (
        <EmptyState kind="no-data" compact description="No data yet. Add the tables, views or metric views questions should be answered from." />
      ) : (
        <ul aria-label="Assets" className="flex flex-col divide-y divide-border rounded-md border border-border">
          {assets.map((a) => (
            <li key={a.full_name} className="flex items-center gap-2 px-3 py-1.5">
              <ObjectIcon kind={a.type} label={TYPES.find((t) => t.value === a.type)?.label} />
              <span className="min-w-0 flex-1 font-mono text-xs break-all text-ink">{a.full_name}</span>
              {readOnly ? null : (
                <Button size="xs" variant="ghost" iconOnly icon={Trash2} aria-label={`Remove ${a.full_name}`} onClick={() => onChange(assets.filter((x) => x.full_name !== a.full_name))} />
              )}
            </li>
          ))}
        </ul>
      )}
      {readOnly ? null : (
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            add();
          }}
        >
          <div className="w-36">
            <Select aria-label="Asset type" value={type} onValueChange={(v) => setType(v as QaAssetType)} options={TYPES} />
          </div>
          <div className="min-w-48 flex-1">
            <Field id="qa-asset-name" label="Full name" error={invalid ? "Use catalog.schema.name." : duplicate ? "Already added." : null}>
              <Input id="qa-asset-name" mono placeholder="catalog.schema.table" value={name} onChange={(e) => setName(e.target.value)} />
            </Field>
          </div>
          <Button type="submit" icon={Plus} disabled={!trimmed || invalid || duplicate || assets.length >= MAX_ASSETS}>
            Add
          </Button>
        </form>
      )}
    </div>
  );
}
