import type { ModelTask, PiiMode, ServedEntity, ServingEndpoint, ServingLevel, ServingSize, ServingState } from "@/lib/api/endpoints/ai";

// Labels and access helpers of serving endpoints (business-spec ai,
// workspace_objects serving_endpoint: CAN_VIEW < CAN_QUERY < CAN_MANAGE).

export const SERVING_STATES: ServingState[] = ["READY", "NOT_READY", "UPDATE_FAILED", "STOPPED"];

export const STATE_STYLE: Record<ServingState, { status: string; label: string }> = {
  READY: { status: "ready", label: "Ready" },
  NOT_READY: { status: "provisioning", label: "Not ready" },
  UPDATE_FAILED: { status: "failed", label: "Update failed" },
  STOPPED: { status: "cancelled", label: "Stopped" },
};

export const LEVELS: ServingLevel[] = ["CAN_VIEW", "CAN_QUERY", "CAN_MANAGE"];

export const LEVEL_TEXT: Record<ServingLevel, string> = {
  CAN_VIEW: "sees the endpoint, its configuration and usage",
  CAN_QUERY: "also calls it through the AI gateway",
  CAN_MANAGE: "also changes its served entities, traffic, gateway settings, inference table and permissions, and deletes it",
};

/** Why a setting is read-only below CAN_MANAGE (access cue). */
export const MANAGE_REASON = "Needs CAN_MANAGE on this endpoint.";

export const SIZES: ServingSize[] = ["Small", "Medium", "Large"];

export const TASKS: ModelTask[] = ["chat", "completions", "embeddings"];

export const TASK_LABEL: Record<ModelTask, string> = { chat: "Chat", completions: "Completions", embeddings: "Embeddings" };

export const PII_LABEL: Record<PiiMode, string> = {
  none: "Off",
  block: "Block requests and answers with PII",
  mask: "Mask PII in requests and answers",
};

/** Whether the caller's level reaches `level` (null: no access). */
export function reaches(held: ServingLevel | null | undefined, level: ServingLevel): boolean {
  if (!held) return false;
  return LEVELS.indexOf(held) >= LEVELS.indexOf(level);
}

export function isExternal(entity: ServedEntity): boolean {
  return Boolean(entity.external_model);
}

/** "main.ml.churn @champion", "main.ml.churn v3" or "openai-prod: gpt-4o-mini (chat)". */
export function describeEntity(entity: ServedEntity): string {
  const external = entity.external_model;
  if (external) return `${external.connection ?? entity.entity_name ?? "?"}: ${external.provider_model ?? "?"}${external.task ? ` (${external.task})` : ""}`;
  const version = entity.entity_version ?? "";
  const ref = /^\d+$/.test(version) ? `v${version}` : version ? `@${version.replace(/^@/, "")}` : "";
  return [entity.entity_name ?? entity.name, ref].filter(Boolean).join(" ");
}

/** Traffic share of a served entity in percent (one entity and no split: 100). */
export function trafficOf(endpoint: ServingEndpoint, entity: string): number {
  const routes = endpoint.config.traffic ?? [];
  if (routes.length === 0) return endpoint.config.served_entities.length === 1 ? 100 : 0;
  return routes.find((r) => r.served_entity === entity)?.percentage ?? 0;
}

/** The tasks an endpoint answers: external entities say so; a catalog model is taken as chat-capable. */
export function endpointTasks(endpoint: ServingEndpoint): ModelTask[] {
  const tasks = new Set<ModelTask>();
  for (const entity of endpoint.config.served_entities) tasks.add(entity.external_model?.task ?? "chat");
  return [...tasks];
}
