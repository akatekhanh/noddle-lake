"use client";

import { ErrorBanner, Field, Input, Select } from "@/components/kit";
import { DEPLOYMENT_MODES, MODE_LABEL, modeText, quotaDefault, quotaText } from "@/features/tenancy/labels";
import { EnginesField } from "@/features/tenancy/engines-field";
import { ProductsField } from "@/features/tenancy/products-field";
import type { AddOnEngine, CreateAccount, DeploymentMode, ProductId } from "@/lib/api/types";
import { isValidAccountName, isValidName } from "@/lib/session/dev-token";
import { ACCOUNT_RULE, NAME_RULE } from "@/lib/session/rules";

export type AccountForm = {
  name: string;
  displayName: string;
  region: string;
  mode: DeploymentMode;
  firstAdmin: string;
  maxWorkspaces: string;
  creationsPerDay: string;
  maxRunningWorkers: string;
  products: ProductId[];
  engines: AddOnEngine[];
};

type Errors = Partial<Record<keyof AccountForm, string>>;

export const PRODUCTS_RULE = "Pick at least one product.";

export function emptyAccountForm(): AccountForm {
  return {
    name: "",
    displayName: "",
    region: "",
    mode: "saas",
    firstAdmin: "",
    maxWorkspaces: String(quotaDefault("max_workspaces")),
    creationsPerDay: String(quotaDefault("workspace_creations_per_day")),
    maxRunningWorkers: String(quotaDefault("max_running_workers")),
    products: ["lakehouse", "ai"],
    engines: [],
  };
}

/** A quota field: a whole number, 0 or more. */
export function parseQuota(value: string): number | null {
  return /^\d{1,6}$/.test(value.trim()) ? Number(value.trim()) : null;
}

export const QUOTA_RULE = "A whole number, 0 or more.";

export function validateAccountForm(form: AccountForm): Errors {
  const errors: Errors = {};
  if (!isValidAccountName(form.name.trim())) errors.name = ACCOUNT_RULE;
  if (!isValidName(form.firstAdmin.trim())) errors.firstAdmin = NAME_RULE;
  if (parseQuota(form.maxWorkspaces) === null) errors.maxWorkspaces = QUOTA_RULE;
  if (parseQuota(form.creationsPerDay) === null) errors.creationsPerDay = QUOTA_RULE;
  if (parseQuota(form.maxRunningWorkers) === null) errors.maxRunningWorkers = QUOTA_RULE;
  if (form.products.length === 0) errors.products = PRODUCTS_RULE;
  return errors;
}

export function toCreateAccount(form: AccountForm): CreateAccount {
  const optional = (value: string) => (value.trim() === "" ? undefined : value.trim());
  return {
    name: form.name.trim(),
    display_name: optional(form.displayName),
    region: optional(form.region),
    deployment_mode: form.mode,
    first_admin: form.firstAdmin.trim(),
    quotas: {
      max_workspaces: parseQuota(form.maxWorkspaces)!,
      workspace_creations_per_day: parseQuota(form.creationsPerDay)!,
      max_running_workers: parseQuota(form.maxRunningWorkers)!,
    },
    products: form.products,
    engines: form.engines,
  };
}

type Props = {
  form: AccountForm;
  onChange: (form: AccountForm) => void;
  errors: Errors;
  error: unknown;
  onSubmit: () => void;
};

/** Fields of createAccount: name, display name, region, mode, first admin, products, engines, quotas. */
export function CreateAccountForm({ form, onChange, errors, error, onSubmit }: Props) {
  const set = (key: Exclude<keyof AccountForm, "products" | "engines">) => (value: string) => onChange({ ...form, [key]: value });
  const input = (key: Exclude<keyof AccountForm, "products" | "engines">, id: string, extra: { inputMode?: "numeric"; placeholder?: string } = {}) => (
    <Input
      id={id}
      value={form[key]}
      onChange={(event) => set(key)(event.target.value)}
      aria-invalid={errors[key] ? true : undefined}
      aria-describedby={errors[key] ? `${id}-error` : undefined}
      {...extra}
    />
  );
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        onSubmit();
      }}
    >
      <Field id="account-name" label="Name" hint="Unique on the platform and never reused. Lowercase letters, digits and hyphens." error={errors.name}>
        {input("name", "account-name")}
      </Field>
      <Field id="account-display-name" label="Display name" hint="Optional.">
        {input("displayName", "account-display-name")}
      </Field>
      <Field id="account-region" label="Region" hint="Region of the account's metastore and storage. Optional.">
        {input("region", "account-region", { placeholder: "eu-west-1" })}
      </Field>
      <Field id="account-mode" label="Deployment mode" hint={`${modeText(form.mode)} Fixed after creation.`}>
        <Select
          id="account-mode"
          aria-label="Deployment mode"
          value={form.mode}
          onValueChange={(value) => set("mode")(value)}
          options={DEPLOYMENT_MODES.map((mode) => ({ value: mode, label: MODE_LABEL[mode] }))}
        />
      </Field>
      <Field id="account-first-admin" label="First account admin" hint="Principal name; signs in to the account console and manages the rest." error={errors.firstAdmin}>
        {input("firstAdmin", "account-first-admin")}
      </Field>
      <ProductsField value={form.products} onChange={(products) => onChange({ ...form, products })} error={errors.products} />
      <EnginesField value={form.engines} onChange={(engines) => onChange({ ...form, engines })} />
      <div className="grid gap-4 sm:grid-cols-2">
        <Field id="quota-max-workspaces" label="Max workspaces" hint={quotaText("max_workspaces")} error={errors.maxWorkspaces}>
          {input("maxWorkspaces", "quota-max-workspaces", { inputMode: "numeric" })}
        </Field>
        <Field id="quota-creations-per-day" label="Workspace creations per day" hint={quotaText("workspace_creations_per_day")} error={errors.creationsPerDay}>
          {input("creationsPerDay", "quota-creations-per-day", { inputMode: "numeric" })}
        </Field>
        <Field id="quota-max-running-workers" label="Max running compute workers" hint={quotaText("max_running_workers")} error={errors.maxRunningWorkers}>
          {input("maxRunningWorkers", "quota-max-running-workers", { inputMode: "numeric" })}
        </Field>
      </div>
      {error ? <ErrorBanner error={error} /> : null}
      <button type="submit" hidden />
    </form>
  );
}
