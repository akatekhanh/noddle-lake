"use client";

import { useState } from "react";
import { Button, Card, ErrorBanner, Field, Input, useToast } from "@/components/kit";
import { quotaLimit, quotaRows, quotaText } from "@/features/tenancy/labels";
import { EnginesField } from "@/features/tenancy/engines-field";
import { DEFAULT_PRODUCTS, ProductsField } from "@/features/tenancy/products-field";
import type { Account, AddOnEngine, ProductId } from "@/lib/api/types";
import { parseQuota, PRODUCTS_RULE, QUOTA_RULE } from "./create-account-form";
import { useUpdateAccount } from "./queries";

/**
 * Display name, quotas, products and add-on engines (updateAccount); mount with a key that
 * changes when the account does. Turning a product off hides its objects, it
 * does not delete them.
 */
export function AccountSettingsForm({ account }: { account: Account }) {
  const [maxRow, perDayRow] = quotaRows(account);
  const [displayName, setDisplayName] = useState(account.display_name ?? "");
  const [maxWorkspaces, setMaxWorkspaces] = useState(String(maxRow!.limit));
  const [perDay, setPerDay] = useState(String(perDayRow!.limit));
  const workersLimit = quotaLimit(account, "max_running_workers");
  const [maxWorkers, setMaxWorkers] = useState(String(workersLimit));
  const savedProducts = account.products?.length ? account.products : [...DEFAULT_PRODUCTS];
  const [products, setProducts] = useState<ProductId[]>(savedProducts);
  const savedEngines = account.engines ?? [];
  const [engines, setEngines] = useState<AddOnEngine[]>(savedEngines);
  const update = useUpdateAccount(account.id);
  const { toast } = useToast();
  const max = parseQuota(maxWorkspaces);
  const day = parseQuota(perDay);
  const workers = parseQuota(maxWorkers);
  const productsChanged = products.join() !== savedProducts.join();
  const enginesChanged = engines.join() !== savedEngines.join();
  const dirty = displayName !== (account.display_name ?? "") || max !== maxRow!.limit || day !== perDayRow!.limit || workers !== workersLimit || productsChanged || enginesChanged;
  const invalid = max === null || day === null || workers === null || products.length === 0;

  const save = () => {
    if (invalid) return;
    // A saved change re-keys this form (the slide-over mounts it per account
    // state), so a mutate-level onSuccess would be dropped with the old
    // instance; the promise still settles after the remount.
    update
      .mutateAsync({
        display_name: displayName.trim(),
        quotas: { max_workspaces: max, workspace_creations_per_day: day, max_running_workers: workers },
        ...(productsChanged ? { products } : {}),
        ...(enginesChanged ? { engines } : {}),
      })
      .then(
        () => toast({ title: `Account ${account.name} updated.` }),
        () => undefined, // shown by the ErrorBanner below
      );
  };

  return (
    <Card
      title="Settings"
      footer={
        <div className="flex justify-end">
          <Button variant="primary" size="sm" disabled={!dirty || invalid} loading={update.isPending} onClick={save}>
            Save changes
          </Button>
        </div>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <Field id="settings-display-name" label="Display name">
          <Input id="settings-display-name" value={displayName} onChange={(event) => setDisplayName(event.target.value)} />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field id="settings-max-workspaces" label="Max workspaces" error={max === null ? QUOTA_RULE : null}>
            <Input id="settings-max-workspaces" inputMode="numeric" value={maxWorkspaces} onChange={(event) => setMaxWorkspaces(event.target.value)} aria-invalid={max === null ? true : undefined} />
          </Field>
          <Field id="settings-creations-per-day" label="Workspace creations per day" error={day === null ? QUOTA_RULE : null}>
            <Input id="settings-creations-per-day" inputMode="numeric" value={perDay} onChange={(event) => setPerDay(event.target.value)} aria-invalid={day === null ? true : undefined} />
          </Field>
          <Field id="settings-max-running-workers" label="Max running compute workers" hint={quotaText("max_running_workers")} error={workers === null ? QUOTA_RULE : null}>
            <Input
              id="settings-max-running-workers"
              inputMode="numeric"
              value={maxWorkers}
              onChange={(event) => setMaxWorkers(event.target.value)}
              aria-invalid={workers === null ? true : undefined}
            />
          </Field>
        </div>
        <ProductsField id="settings-products" value={products} onChange={setProducts} error={products.length === 0 ? PRODUCTS_RULE : undefined} />
        <EnginesField id="settings-engines" value={engines} onChange={setEngines} saved={savedEngines} />
        {update.error ? <ErrorBanner error={update.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Card>
  );
}
