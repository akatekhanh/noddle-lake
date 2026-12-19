import type { ServedEntity, ServingEndpoint } from "@/lib/api/endpoints/ai";
import type { AgentConfig } from "@/lib/api/endpoints/ai-agents";
import type { ModelAlias, ModelVersion } from "@/lib/api/types";

// Which serving endpoints serve an agent (business-spec ai.agents): a served
// entity that names catalog.schema.model (no external model) whose version -
// entity_version as a number or an alias, else the newest - has kind agent.

export type AgentEntity = { entity: ServedEntity; model: string; version: ModelVersion; agent: AgentConfig | null };

export type AgentEndpoint = { endpoint: ServingEndpoint; entities: AgentEntity[] };

/** catalog.schema.model names of an endpoint's catalog-model entities. */
export function servedModels(endpoint: ServingEndpoint): string[] {
  return endpoint.config.served_entities
    .filter((e) => !e.external_model && (e.entity_name ?? "").split(".").length === 3)
    .map((e) => e.entity_name as string);
}

/** The version a served entity resolves to: a number, an alias of the model, or the newest; undefined when unknown. */
export function resolveVersion(entity: ServedEntity, versions: readonly ModelVersion[], aliases: readonly ModelAlias[] = []): ModelVersion | undefined {
  const ref = (entity.entity_version ?? "").trim().replace(/^@/, "");
  if (ref === "") return [...versions].sort((a, b) => b.version - a.version)[0];
  if (/^\d+$/.test(ref)) return versions.find((v) => v.version === Number(ref));
  const alias = aliases.find((a) => a.alias_name === ref);
  return alias ? versions.find((v) => v.version === alias.version_num) : undefined;
}

export function isAgentVersion(version: ModelVersion | undefined): boolean {
  return version?.kind === "agent";
}

/**
 * The agent entities of an endpoint, given the versions of each served
 * model (undefined while loading or refused) and the models' aliases.
 */
export function agentEntities(
  endpoint: ServingEndpoint,
  versionsOf: (model: string) => readonly ModelVersion[] | undefined,
  aliasesOf: (model: string) => readonly ModelAlias[] = () => [],
): AgentEntity[] {
  const found: AgentEntity[] = [];
  for (const entity of endpoint.config.served_entities) {
    const model = entity.entity_name ?? "";
    if (entity.external_model || model.split(".").length !== 3) continue;
    const version = resolveVersion(entity, versionsOf(model) ?? [], aliasesOf(model));
    if (version && isAgentVersion(version)) found.push({ entity, model, version, agent: version.agent ?? null });
  }
  return found;
}

/** Endpoints with at least one agent entity, by name. */
export function agentEndpoints(endpoints: readonly ServingEndpoint[], versionsOf: (model: string) => readonly ModelVersion[] | undefined, aliasesOf?: (model: string) => readonly ModelAlias[]): AgentEndpoint[] {
  return endpoints
    .map((endpoint) => ({ endpoint, entities: agentEntities(endpoint, versionsOf, aliasesOf) }))
    .filter((e) => e.entities.length > 0)
    .sort((a, b) => a.endpoint.name.localeCompare(b.endpoint.name));
}

/** Endpoints an agent can think with: an external chat model (the caller of the agent needs CAN_QUERY on it). */
export function chatModelEndpoints(endpoints: readonly ServingEndpoint[] | undefined): ServingEndpoint[] {
  return (endpoints ?? []).filter((e) => e.config.served_entities.some((s) => s.external_model && (s.external_model.task ?? "chat") === "chat"));
}
