import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getAiFunctionSettings, updateAiFunctionSettings, type UpdateAiFunctionSettings } from "@/lib/api/endpoints/ai-functions";

// Workspace AI function defaults (phase 14): read by every member, replaced
// by workspace admins. The answer of a save is the new state, so the cache
// takes it as is.
export const aiFunctionKeys = {
  settings: (workspaceId: string) => ["ai-functions", workspaceId] as const,
};

export function useAiFunctionSettings(workspaceId: string) {
  return useQuery({ queryKey: aiFunctionKeys.settings(workspaceId), queryFn: () => getAiFunctionSettings(workspaceId) });
}

export function useUpdateAiFunctionSettings(workspaceId: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: UpdateAiFunctionSettings) => updateAiFunctionSettings(workspaceId, body),
    onSuccess: (settings) => client.setQueryData(aiFunctionKeys.settings(workspaceId), settings),
  });
}
