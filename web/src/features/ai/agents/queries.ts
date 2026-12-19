"use client";

import { useMutation, useQueries, useQueryClient } from "@tanstack/react-query";
import { objectKeys } from "@/features/catalog/objects/queries";
import { createAgentVersion, type AgentConfig } from "@/lib/api/endpoints/ai-agents";
import { listModelVersions } from "@/lib/api/endpoints/uc-objects";
import { refreshAfterWrite } from "@/lib/api/query-client";
import type { ModelVersion } from "@/lib/api/types";
import { useAllModels, useServingEndpoints } from "../queries";
import { agentEndpoints, servedModels, type AgentEndpoint } from "./agent-endpoints";

// Hooks of the Agents area. Versions are read with the catalog's own query
// key (objectKeys.versions) so the model pages and this list share a cache.

/** Registers the model's next version as an agent; its version list is refetched. */
export function useCreateAgentVersion(model: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ agent, comment }: { agent: AgentConfig; comment?: string }) => createAgentVersion(model, agent, comment),
    onSuccess: () => refreshAfterWrite(client, objectKeys.versions(model)),
  });
}

export type AgentEndpointsQuery = {
  data: AgentEndpoint[] | undefined;
  isPending: boolean;
  error: unknown;
  refetch: () => void;
};

/**
 * Serving endpoints (CAN_VIEW) that serve an agent version: every
 * catalog-model entity's versions are listed once per model. A model whose
 * versions the caller may not list counts as no agent.
 */
export function useAgentEndpoints(): AgentEndpointsQuery {
  const endpoints = useServingEndpoints();
  const models = useAllModels();
  const names = [...new Set((endpoints.data ?? []).flatMap(servedModels))].sort();
  const versions = useQueries({
    queries: names.map((name) => ({
      queryKey: objectKeys.versions(name),
      queryFn: () => listModelVersions(name),
      staleTime: 30_000,
      retry: false,
    })),
  });
  const byModel = new Map<string, ModelVersion[] | undefined>(names.map((name, i) => [name, versions[i]?.data]));
  const settled = versions.every((v) => !v.isPending);
  const aliasesOf = (model: string) => models.data?.find((m) => (m.full_name ?? [m.catalog_name, m.schema_name, m.name].join(".")) === model)?.aliases ?? [];
  const data = endpoints.data && settled ? agentEndpoints(endpoints.data, (model) => byModel.get(model), aliasesOf) : undefined;
  return {
    data,
    isPending: endpoints.isPending || !settled,
    error: endpoints.error,
    refetch: () => void endpoints.refetch(),
  };
}
