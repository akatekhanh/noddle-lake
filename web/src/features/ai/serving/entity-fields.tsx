"use client";

import { useQuery } from "@tanstack/react-query";
import { Trash2 } from "lucide-react";
import { Button, Field, Input, Select } from "@/components/kit";
import { listModelVersions } from "@/lib/api/endpoints/uc-objects";
import type { RegisteredModel } from "@/lib/api/types";
import { FeatureSpecEntityFields } from "../feature-tables/feature-spec-entity";
import { Check } from "../shared/check";
import { useProviderConnections } from "../queries";
import type { EntityDraft, EntityErrors, EntityKind } from "./form";
import { SIZES, TASK_LABEL, TASKS } from "./model";

type Props = {
  index: number;
  entity: EntityDraft;
  errors: EntityErrors;
  models: RegisteredModel[] | undefined;
  onChange: (patch: Partial<EntityDraft>) => void;
  onRemove: (() => void) | null;
};

const KIND_OPTIONS: { value: EntityKind; label: string }[] = [
  { value: "model_version", label: "Catalog model version" },
  { value: "external_model", label: "External model (provider connection)" },
  { value: "feature_spec", label: "Feature spec (online features)" },
];

function useVersions(model: string) {
  return useQuery({ queryKey: ["model", model, "versions"], queryFn: () => listModelVersions(model), enabled: model.split(".").length === 3 });
}

/** One served entity of the editor: what it serves, where, and its traffic share. */
export function EntityFields({ index, entity, errors, models, onChange, onRemove }: Props) {
  const id = `entity-${entity.key}`;
  const label = `Served entity ${index + 1}`;
  return (
    <fieldset aria-label={label} className="flex flex-col gap-3 rounded-md border border-border p-3">
      <div className="flex items-center justify-between gap-2">
        <legend className="text-xs font-semibold text-ink">{label}</legend>
        {onRemove ? <Button size="sm" variant="ghost" icon={Trash2} iconOnly aria-label={`Remove ${label.toLowerCase()}`} onClick={onRemove} /> : null}
      </div>
      <Field id={`${id}-kind`} label="Serves">
        <Select id={`${id}-kind`} aria-label={`${label} serves`} value={entity.kind} onValueChange={(kind) => onChange({ kind: kind as EntityKind })} options={KIND_OPTIONS} />
      </Field>
      {entity.kind === "model_version" ? (
        <ModelFields id={id} label={label} entity={entity} errors={errors} models={models} onChange={onChange} />
      ) : entity.kind === "feature_spec" ? (
        <FeatureSpecEntityFields id={id} label={label} value={entity.featureSpec} error={errors.featureSpec} onChange={(featureSpec) => onChange({ featureSpec })} />
      ) : (
        <ExternalFields id={id} label={label} entity={entity} errors={errors} onChange={onChange} />
      )}
      <Field id={`${id}-traffic`} label="Traffic (%)" error={errors.percentage}>
        <Input
          id={`${id}-traffic`}
          inputMode="numeric"
          className="w-24"
          aria-label={`${label} traffic`}
          aria-invalid={errors.percentage ? true : undefined}
          value={entity.percentage}
          onChange={(e) => onChange({ percentage: e.target.value })}
        />
      </Field>
    </fieldset>
  );
}

type PartProps = { id: string; label: string; entity: EntityDraft; errors: EntityErrors; onChange: (patch: Partial<EntityDraft>) => void };

function ModelFields({ id, label, entity, errors, models, onChange }: PartProps & { models: RegisteredModel[] | undefined }) {
  const versions = useVersions(entity.model);
  const aliases = models?.find((m) => m.full_name === entity.model)?.aliases ?? [];
  const versionOptions = [
    ...aliases.map((a) => ({ value: a.alias_name ?? "", label: `@${a.alias_name} (version ${a.version_num})` })),
    ...(versions.data ?? []).map((v) => ({ value: String(v.version), label: `Version ${v.version}${v.status === "READY" ? "" : ` (${v.status.toLowerCase().replaceAll("_", " ")})`}` })),
  ];
  return (
    <>
      <Field id={`${id}-model`} label="Registered model" hint="EXECUTE on it is checked as you, the endpoint's creator." error={errors.model}>
        <Select
          id={`${id}-model`}
          aria-label={`${label} model`}
          value={entity.model}
          onValueChange={(model) => onChange({ model, version: "" })}
          placeholder={models === undefined ? "Loading..." : models.length === 0 ? "No registered models" : "Pick a model"}
          options={(models ?? []).map((m) => ({ value: m.full_name ?? "", label: m.full_name ?? m.name ?? "" }))}
        />
      </Field>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field id={`${id}-version`} label="Version or alias" hint="An alias follows whichever version it points at." error={errors.version}>
          <Select
            id={`${id}-version`}
            aria-label={`${label} version`}
            value={entity.version}
            disabled={entity.model === ""}
            onValueChange={(version) => onChange({ version })}
            placeholder={entity.model === "" ? "Pick the model first" : versions.isLoading ? "Loading..." : "Pick a version"}
            options={versionOptions}
          />
        </Field>
        <Field id={`${id}-size`} label="Compute size">
          <Select id={`${id}-size`} aria-label={`${label} compute size`} value={entity.size} onValueChange={(size) => onChange({ size: size as EntityDraft["size"] })} options={SIZES.map((s) => ({ value: s, label: s }))} />
        </Field>
      </div>
      <Check id={`${id}-scale`} label="Scale to zero when idle" checked={entity.scaleToZero} onChange={(scaleToZero) => onChange({ scaleToZero })} hint="The first call after idle waits for a cold start." />
    </>
  );
}

function ExternalFields({ id, label, entity, errors, onChange }: PartProps) {
  const connections = useProviderConnections();
  return (
    <>
      <Field
        id={`${id}-connection`}
        label="Provider connection"
        hint="An OPENAI_COMPATIBLE catalog connection; its key stays in the data plane. USE CONNECTION is checked as you."
        error={errors.connection ?? (connections.error ? "The connections could not be loaded; close and reopen to retry." : undefined)}
      >
        <Select
          id={`${id}-connection`}
          aria-label={`${label} connection`}
          value={entity.connection}
          onValueChange={(connection) => onChange({ connection })}
          placeholder={connections.isPending ? "Loading..." : connections.data?.length === 0 ? "No OPENAI_COMPATIBLE connections" : "Pick a connection"}
          options={(connections.data ?? []).map((c) => ({ value: c.name ?? "", label: c.options?.base_url ? `${c.name} (${c.options.base_url})` : (c.name ?? "") }))}
        />
      </Field>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field id={`${id}-provider-model`} label="Provider model" error={errors.providerModel}>
          <Input
            id={`${id}-provider-model`}
            aria-label={`${label} provider model`}
            aria-invalid={errors.providerModel ? true : undefined}
            placeholder="gpt-4o-mini"
            value={entity.providerModel}
            onChange={(e) => onChange({ providerModel: e.target.value })}
          />
        </Field>
        <Field id={`${id}-task`} label="Task">
          <Select id={`${id}-task`} aria-label={`${label} task`} value={entity.task} onValueChange={(task) => onChange({ task: task as EntityDraft["task"] })} options={TASKS.map((t) => ({ value: t, label: TASK_LABEL[t] }))} />
        </Field>
      </div>
    </>
  );
}
