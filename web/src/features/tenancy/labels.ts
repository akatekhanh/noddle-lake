import { contract } from "@/generated/contract";
import type { Account, AccountQuotas, DataPlaneKind, DeploymentMode } from "@/lib/api/types";

// Words and defaults of the tenancy model (business-spec tenancy), shared by
// the platform console and the account console.

export const MODE_LABEL: Record<DeploymentMode, string> = { saas: "SaaS", hybrid: "Hybrid", byoc: "BYOC" };

export const DEPLOYMENT_MODES = Object.keys(MODE_LABEL) as DeploymentMode[];

/** business-spec tenancy.modes, one sentence per mode. */
export function modeText(mode: DeploymentMode): string {
  return contract.tenancy.modes.find((m) => m.id === mode)?.text ?? "";
}

export const KIND_LABEL: Record<DataPlaneKind, string> = { managed: "Managed", customer: "Customer" };

export function kindText(kind: DataPlaneKind): string {
  return contract.tenancy.dataPlaneKinds.find((k) => k.id === kind)?.text ?? "";
}

export type QuotaName = keyof Required<AccountQuotas>;

const QUOTA_LABEL: Record<QuotaName, string> = {
  max_workspaces: "Workspaces",
  workspace_creations_per_day: "Created in the last 24 hours",
  max_running_workers: "Running compute workers",
};

/** The contract default of a quota (tenancy.quotas[].default). */
export function quotaDefault(name: QuotaName): number {
  return Number(contract.tenancy.quotas.find((q) => q.name === name)?.default ?? 0);
}

/** The account's limit for a quota: its own value, else the contract default. */
export function quotaLimit(account: Account, name: QuotaName): number {
  return account.quotas?.[name] ?? quotaDefault(name);
}

export function quotaText(name: QuotaName): string {
  return contract.tenancy.quotas.find((q) => q.name === name)?.text ?? "";
}

export type QuotaRow = { name: QuotaName; label: string; used: number; limit: number };

/** Usage against each quota; an absent quota is its contract default, absent usage is 0. */
export function quotaRows(account: Account): QuotaRow[] {
  const limit = (name: QuotaName) => account.quotas?.[name] ?? quotaDefault(name);
  return [
    { name: "max_workspaces", label: QUOTA_LABEL.max_workspaces, used: account.usage?.workspaces ?? account.workspace_count, limit: limit("max_workspaces") },
    {
      name: "workspace_creations_per_day",
      label: QUOTA_LABEL.workspace_creations_per_day,
      used: account.usage?.workspaces_created_last_24h ?? 0,
      limit: limit("workspace_creations_per_day"),
    },
  ];
}

/** The quotas a createWorkspace call would exceed now (usage may lag; the server decides). */
export function exhaustedQuotas(account: Account): QuotaRow[] {
  return quotaRows(account).filter((row) => row.used >= row.limit);
}
