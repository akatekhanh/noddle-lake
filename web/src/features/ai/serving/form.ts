import type { ModelTask, ServedEntity, ServingEndpointConfig, ServingSize, TrafficRoute } from "@/lib/api/endpoints/ai";
import { isValidName } from "@/lib/session/dev-token";
import { NAME_RULE } from "@/lib/session/rules";

// The serving endpoint editor as plain data: served entities with their
// traffic share, validation (business-spec ai.serving_endpoints: traffic
// sums to 100) and the request body. Gateway settings are edited on their
// own tab; a save here keeps them as they are.

export type EntityKind = "model_version" | "external_model" | "feature_spec";

export type EntityDraft = {
  /** Local key; the served entity's name is derived on save. */
  key: string;
  kind: EntityKind;
  /** catalog.schema.model (model_version). */
  model: string;
  /** Version number or alias (model_version). */
  version: string;
  size: ServingSize;
  scaleToZero: boolean;
  /** OPENAI_COMPATIBLE connection name (external_model). */
  connection: string;
  providerModel: string;
  task: ModelTask;
  /** catalog.schema.spec (feature_spec, phase 17). */
  featureSpec: string;
  /** Traffic share in percent, as typed. */
  percentage: string;
};

export type EndpointDraft = { name: string; entities: EntityDraft[] };

let nextKey = 0;

export function newEntity(kind: EntityKind = "model_version", patch: Partial<EntityDraft> = {}): EntityDraft {
  nextKey += 1;
  return {
    key: `e${nextKey}`,
    kind,
    model: "",
    version: "",
    size: "Small",
    scaleToZero: true,
    connection: "",
    providerModel: "",
    task: "chat",
    featureSpec: "",
    percentage: "100",
    ...patch,
  };
}

export function initialDraft(patch: Partial<EntityDraft> = {}): EndpointDraft {
  return { name: "", entities: [newEntity(patch.kind ?? "model_version", patch)] };
}

/** Sum of the typed shares; a share that is not a whole number counts as 0. */
export function trafficTotal(entities: EntityDraft[]): number {
  return entities.reduce((sum, e) => sum + (/^\d+$/.test(e.percentage.trim()) ? Number(e.percentage) : 0), 0);
}

/** Splits 100 evenly over `count` entities, the remainder on the first. */
export function evenSplit(count: number): number[] {
  if (count <= 0) return [];
  const share = Math.floor(100 / count);
  return Array.from({ length: count }, (_, i) => (i === 0 ? 100 - share * (count - 1) : share));
}

export type EntityErrors = Partial<Record<"model" | "version" | "connection" | "providerModel" | "featureSpec" | "percentage", string>>;
export type DraftErrors = { name?: string; traffic?: string; entities: Record<string, EntityErrors> };

export function hasErrors(errors: DraftErrors): boolean {
  return Boolean(errors.name || errors.traffic || Object.values(errors.entities).some((e) => Object.keys(e).length > 0));
}

export function validate(draft: EndpointDraft, options: { editing?: boolean } = {}): DraftErrors {
  const errors: DraftErrors = { entities: {} };
  if (!options.editing) {
    if (draft.name.trim() === "") errors.name = "Name the endpoint.";
    else if (!isValidName(draft.name.trim())) errors.name = NAME_RULE;
  }
  if (draft.entities.length === 0) errors.traffic = "Serve at least one entity.";
  for (const entity of draft.entities) {
    const e: EntityErrors = {};
    if (entity.kind === "model_version") {
      if (entity.model.trim().split(".").length !== 3) e.model = "Pick a registered model (catalog.schema.model).";
      if (entity.version.trim() === "") e.version = "Pick a version or an alias.";
    } else if (entity.kind === "feature_spec") {
      if (entity.featureSpec.trim().split(".").length !== 3) e.featureSpec = "Pick a feature spec (catalog.schema.spec).";
    } else {
      if (entity.connection === "") e.connection = "Pick a provider connection.";
      if (entity.providerModel.trim() === "") e.providerModel = "Name the provider's model, e.g. gpt-4o-mini.";
    }
    const share = entity.percentage.trim();
    if (!/^\d+$/.test(share) || Number(share) > 100) e.percentage = "A whole number from 0 to 100.";
    errors.entities[entity.key] = e;
  }
  const total = trafficTotal(draft.entities);
  if (!errors.traffic && draft.entities.length > 0 && total !== 100) errors.traffic = `Traffic adds up to ${total}%; it must be exactly 100%.`;
  return errors;
}

function slug(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 48);
}

/** Served entity names: from the model and version, or the connection and provider model; unique within the endpoint. */
export function entityNames(entities: EntityDraft[]): string[] {
  const used = new Set<string>();
  return entities.map((e) => {
    const base =
      e.kind === "model_version"
        ? slug(`${e.model.split(".").at(-1) ?? "model"}-${e.version.replace(/^@/, "")}`)
        : e.kind === "feature_spec"
          ? slug(e.featureSpec.split(".").at(-1) ?? "features")
          : slug(`${e.connection}-${e.providerModel}`);
    let name = base || "entity";
    for (let n = 2; used.has(name); n += 1) name = `${base}-${n}`;
    used.add(name);
    return name;
  });
}

function toEntity(draft: EntityDraft, name: string): ServedEntity {
  if (draft.kind === "feature_spec") return { name, entity_name: draft.featureSpec.trim(), entity_type: "feature_spec" };
  if (draft.kind === "external_model") {
    return {
      name,
      entity_name: draft.connection,
      external_model: { connection: draft.connection, provider_model: draft.providerModel.trim(), task: draft.task },
    };
  }
  return {
    name,
    entity_name: draft.model.trim(),
    entity_version: draft.version.trim().replace(/^@/, ""),
    compute_size: draft.size,
    scale_to_zero: draft.scaleToZero,
  };
}

export const DEFAULT_GATEWAY: Omit<ServingEndpointConfig, "served_entities" | "traffic"> = {
  rate_limits: [],
  usage_tracking: true,
  payload_logging: false,
  guardrails: null,
};

/** The config to send: these entities and their traffic, with `base`'s gateway settings (or the defaults). */
export function toConfig(draft: EndpointDraft, base?: ServingEndpointConfig): ServingEndpointConfig {
  const names = entityNames(draft.entities);
  const traffic: TrafficRoute[] = draft.entities.map((e, i) => ({ served_entity: names[i]!, percentage: Number(e.percentage) }));
  const gateway = gatewayOf(base);
  const kept = gateway.fallback?.filter((name) => names.includes(name));
  return {
    ...DEFAULT_GATEWAY,
    ...gateway,
    ...(kept ? { fallback: kept } : {}),
    served_entities: draft.entities.map((e, i) => toEntity(e, names[i]!)),
    traffic,
  };
}

/** The gateway settings part of a config (everything but entities and traffic), with fallback and the inference table when set. */
export function gatewayOf(config: ServingEndpointConfig | undefined): Omit<ServingEndpointConfig, "served_entities" | "traffic"> {
  if (!config) return { ...DEFAULT_GATEWAY };
  return {
    rate_limits: config.rate_limits ?? [],
    usage_tracking: config.usage_tracking ?? true,
    payload_logging: config.payload_logging ?? false,
    guardrails: config.guardrails ?? null,
    ...(config.fallback ? { fallback: config.fallback } : {}),
    ...(config.inference_table !== undefined ? { inference_table: config.inference_table } : {}),
  };
}

/** An endpoint's config as an editable draft. */
export function fromConfig(name: string, config: ServingEndpointConfig): EndpointDraft {
  const routes = config.traffic ?? [];
  const single = config.served_entities.length === 1 && routes.length === 0;
  return {
    name,
    entities: config.served_entities.map((entity) => {
      const share = single ? 100 : (routes.find((r) => r.served_entity === entity.name)?.percentage ?? 0);
      const external = entity.external_model;
      if (entity.entity_type === "feature_spec") return newEntity("feature_spec", { featureSpec: entity.entity_name ?? "", percentage: String(share) });
      return newEntity(external ? "external_model" : "model_version", {
        model: external ? "" : (entity.entity_name ?? ""),
        version: external ? "" : (entity.entity_version ?? ""),
        size: entity.compute_size ?? "Small",
        scaleToZero: entity.scale_to_zero ?? true,
        connection: external?.connection ?? (external ? (entity.entity_name ?? "") : ""),
        providerModel: external?.provider_model ?? "",
        task: external?.task ?? "chat",
        percentage: String(share),
      });
    }),
  };
}
