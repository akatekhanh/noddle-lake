import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  createRelease,
  decideClosure,
  getFleet,
  getPlatformUsage,
  getSupportView,
  listClosures,
  listNotices,
  listPlatformAudit,
  listStaff,
  listSupportAccess,
  promoteRelease,
  publishNotice,
  requestSupportAccess,
  runUsageRollup,
  setFeatureFlag,
  updateFleetSettings,
  withdrawNotice,
  withdrawSupportAccess,
  type MaintenanceWindow,
  type NoticeDraft,
  type UsageQuery,
} from "@/lib/api/endpoints/platform-ops";
import { refreshAfterWrite } from "@/lib/api/query-client";
import { platformKeys } from "./queries";

// Platform console hooks of phase 11 (staff roles; the server checks each call).
export const opsKeys = {
  all: ["platform", "ops"] as const,
  usage: (q: UsageQuery) => ["platform", "ops", "usage", q] as const,
  staff: ["platform", "ops", "staff"] as const,
  audit: (accountId: string | null, actor: string | null) => ["platform", "ops", "audit", accountId ?? "", actor ?? ""] as const,
  support: (accountId: string | null) => ["platform", "ops", "support", accountId ?? "all"] as const,
  supportView: (id: string) => ["platform", "ops", "support-view", id] as const,
  closures: ["platform", "ops", "closures"] as const,
  notices: ["platform", "ops", "notices"] as const,
  fleet: ["platform", "ops", "fleet"] as const,
};

export function usePlatformUsage(q: UsageQuery, enabled = true) {
  return useQuery({ queryKey: opsKeys.usage(q), queryFn: () => getPlatformUsage(q), enabled, placeholderData: keepPreviousData });
}

export function useRunRollup() {
  const client = useQueryClient();
  return useMutation({ mutationFn: runUsageRollup, onSuccess: () => refreshAfterWrite(client, opsKeys.all) });
}

export function useStaff() {
  return useQuery({ queryKey: opsKeys.staff, queryFn: listStaff });
}

export function usePlatformAudit(accountId: string | null, actor: string | null) {
  return useQuery({ queryKey: opsKeys.audit(accountId, actor), queryFn: () => listPlatformAudit({ account_id: accountId, actor }) });
}

export function useSupportRequests(accountId: string | null = null) {
  return useQuery({ queryKey: opsKeys.support(accountId), queryFn: () => listSupportAccess(accountId) });
}

export function useSupportView(id: string | null) {
  return useQuery({ queryKey: opsKeys.supportView(id ?? ""), queryFn: () => getSupportView(id!), enabled: id !== null, retry: false });
}

export function useRequestSupport() {
  const client = useQueryClient();
  return useMutation({ mutationFn: requestSupportAccess, onSuccess: () => refreshAfterWrite(client, opsKeys.all) });
}

export function useWithdrawSupport() {
  const client = useQueryClient();
  return useMutation({ mutationFn: withdrawSupportAccess, onSuccess: () => refreshAfterWrite(client, opsKeys.all) });
}

export function useClosures() {
  return useQuery({ queryKey: opsKeys.closures, queryFn: listClosures });
}

export function useDecideClosure() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ accountId, decision }: { accountId: string; decision: "confirm" | "cancel" }) => decideClosure(accountId, decision),
    onSuccess: async () => {
      await refreshAfterWrite(client, opsKeys.all);
      return refreshAfterWrite(client, platformKeys.accounts);
    },
  });
}

export function useNotices() {
  return useQuery({ queryKey: opsKeys.notices, queryFn: listNotices });
}

export function usePublishNotice() {
  const client = useQueryClient();
  return useMutation({ mutationFn: (draft: NoticeDraft) => publishNotice(draft), onSuccess: () => refreshAfterWrite(client, opsKeys.notices) });
}

export function useWithdrawNotice() {
  const client = useQueryClient();
  return useMutation({ mutationFn: withdrawNotice, onSuccess: () => refreshAfterWrite(client, opsKeys.notices) });
}

export function useFleet() {
  return useQuery({ queryKey: opsKeys.fleet, queryFn: getFleet });
}

export function useCreateRelease() {
  const client = useQueryClient();
  return useMutation({ mutationFn: createRelease, onSuccess: () => refreshAfterWrite(client, opsKeys.fleet) });
}

export function usePromoteRelease() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ id, ring }: { id: string; ring: "canary" | "general" }) => promoteRelease(id, ring),
    onSuccess: () => refreshAfterWrite(client, opsKeys.fleet),
  });
}

export function useUpdateFleetSettings(accountId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: { release_channel?: string; ring?: string; maintenance_window?: MaintenanceWindow }) => updateFleetSettings(accountId, body),
    onSuccess: () => refreshAfterWrite(client, opsKeys.fleet),
  });
}

export function useSetFeatureFlag(accountId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ flag, enabled }: { flag: string; enabled: boolean }) => setFeatureFlag(accountId, flag, enabled),
    onSuccess: () => refreshAfterWrite(client, opsKeys.fleet),
  });
}
