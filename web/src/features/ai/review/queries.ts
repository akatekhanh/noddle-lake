"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { isApiError } from "@/lib/api/errors";
import { createTraceAssessment, listTraceAssessments, type CreateAssessment } from "@/lib/gateway/ai-agents";

// Review labels of one agent endpoint (assessments, AI gateway, data plane).
// Refusals are not retried; the table may not exist before the first label.

export const MAX_ASSESSMENTS = 500;

export const reviewKeys = {
  assessments: (ws: string, endpoint: string) => ["ai", ws, "review", endpoint, "assessments"] as const,
};

function retryable(count: number, error: unknown): boolean {
  if (isApiError(error) && error.status < 500) return false;
  return count < 2;
}

/** Labels of the endpoint's traces, newest first (SELECT on its assessments table). */
export function useAssessments(endpoint: string, enabled = true) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: reviewKeys.assessments(workspace.id, endpoint),
    queryFn: () => listTraceAssessments(workspace.name, endpoint, { maxResults: MAX_ASSESSMENTS }),
    enabled: enabled && endpoint !== "",
    retry: retryable,
    staleTime: 15_000,
  });
}

/** Labels a trace as the caller (CAN_QUERY); the endpoint's labels are refetched. */
export function useCreateAssessment(endpoint: string) {
  const { workspace } = useWorkspaceRoute();
  const client = useQueryClient();
  return useMutation({
    mutationFn: (body: CreateAssessment) => createTraceAssessment(workspace.name, endpoint, body),
    onSuccess: () => client.invalidateQueries({ queryKey: reviewKeys.assessments(workspace.id, endpoint) }),
  });
}
