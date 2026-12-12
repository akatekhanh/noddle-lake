"use client";

import { Plus } from "lucide-react";
import { useState } from "react";
import { Button, ErrorBanner, Field, Input, SlideOver, useToast } from "@/components/kit";
import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import { isApiError } from "@/lib/api/errors";
import { useAllModels, useCreateServingEndpoint, useUpdateServingConfig } from "../queries";
import { EntityFields } from "./entity-fields";
import { evenSplit, fromConfig, hasErrors, initialDraft, newEntity, toConfig, trafficTotal, validate, type EndpointDraft, type EntityDraft } from "./form";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Editing this endpoint; absent: creating one. */
  endpoint?: ServingEndpoint;
  /** Prefill of the first served entity when creating (e.g. "Serve this model"). */
  prefill?: Partial<EntityDraft>;
  onSaved?: (endpoint: ServingEndpoint) => void;
};

const REFUSAL_HINT: Record<string, string> = {
  PERMISSION_DENIED: "Serving needs WORKSPACE_ACCESS, EXECUTE on each registered model and USE CONNECTION on each connection; editing also needs CAN_MANAGE on the endpoint.",
  INVALID_PARAMETER_VALUE: "Check the served entities: the version or alias must exist and traffic must add up to 100%.",
};

/**
 * Create or edit a serving endpoint in a slide-over: served entities (a
 * catalog model version or alias, or an external model behind a provider
 * connection) with compute size, scale to zero and a traffic split that must
 * sum to 100. Gateway settings are kept as they are (Gateway tab).
 */
export function EndpointEditor(props: Props) {
  // Remount per open so the draft starts from the endpoint or the prefill.
  return props.open ? <Editor key={props.endpoint?.name ?? "new"} {...props} /> : null;
}

function Editor({ open, onOpenChange, endpoint, prefill, onSaved }: Props) {
  const editing = endpoint !== undefined;
  const [draft, setDraft] = useState<EndpointDraft>(() => (endpoint ? fromConfig(endpoint.name, endpoint.config) : initialDraft(prefill)));
  const [touched, setTouched] = useState(false);
  const models = useAllModels();
  const create = useCreateServingEndpoint();
  const update = useUpdateServingConfig(endpoint?.name ?? "");
  const write = editing ? update : create;
  const { toast } = useToast();
  const errors = validate(draft, { editing });
  const shown = touched ? errors : { entities: {} };
  const total = trafficTotal(draft.entities);

  const setEntity = (key: string, patch: Partial<EntityDraft>) =>
    setDraft((d) => ({ ...d, entities: d.entities.map((e) => (e.key === key ? { ...e, ...patch } : e)) }));
  const resplit = (entities: EntityDraft[]) => {
    const shares = evenSplit(entities.length);
    return entities.map((e, i) => ({ ...e, percentage: String(shares[i] ?? 0) }));
  };
  const add = () => setDraft((d) => ({ ...d, entities: resplit([...d.entities, newEntity()]) }));
  const remove = (key: string) => setDraft((d) => ({ ...d, entities: resplit(d.entities.filter((e) => e.key !== key)) }));

  const submit = () => {
    setTouched(true);
    if (hasErrors(errors)) return;
    const config = toConfig(draft, endpoint?.config);
    const done = (saved: ServingEndpoint) => {
      toast({ title: editing ? `Endpoint ${saved.name} is updating.` : `Endpoint ${saved.name} created; it is ready once its served entities start.` });
      onOpenChange(false);
      onSaved?.(saved);
    };
    if (editing) update.mutate(config, { onSuccess: done });
    else create.mutate({ ...config, name: draft.name.trim() }, { onSuccess: done });
  };

  return (
    <SlideOver
      open={open}
      onOpenChange={onOpenChange}
      title={editing ? `Edit ${endpoint.name}` : "Create serving endpoint"}
      subtitle={
        editing
          ? "Replaces the served entities and traffic; gateway settings stay. Your EXECUTE is not what counts: the creator's is re-checked."
          : "You become its creator: your EXECUTE and USE CONNECTION are checked now, and callers need only CAN_QUERY."
      }
      dirty
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" loading={write.isPending} onClick={submit}>
            {editing ? "Save" : "Create"}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        {editing ? null : (
          <Field id="endpoint-name" label="Name" hint="Unique in the workspace; callers pass it as the model name." error={shown.name}>
            <Input id="endpoint-name" autoComplete="off" value={draft.name} aria-invalid={shown.name ? true : undefined} onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))} />
          </Field>
        )}
        {draft.entities.map((entity, index) => (
          <EntityFields
            key={entity.key}
            index={index}
            entity={entity}
            errors={shown.entities[entity.key] ?? {}}
            models={models.data}
            onChange={(patch) => setEntity(entity.key, patch)}
            onRemove={draft.entities.length > 1 ? () => remove(entity.key) : null}
          />
        ))}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <Button size="sm" icon={Plus} onClick={add}>
            Add served entity
          </Button>
          <span className={total === 100 ? "text-xs text-muted tabular-nums" : "text-xs font-medium text-ink tabular-nums"} aria-live="polite">
            Traffic total {total}%
          </span>
        </div>
        {shown.traffic ? (
          <p role="alert" className="text-xs text-destructive">
            {shown.traffic}
          </p>
        ) : null}
        {write.error ? (
          <div className="flex flex-col gap-1">
            <ErrorBanner error={write.error} />
            {isApiError(write.error) && REFUSAL_HINT[write.error.code] ? <p className="text-xs text-muted">{REFUSAL_HINT[write.error.code]}</p> : null}
          </div>
        ) : null}
        <button type="submit" hidden />
      </form>
    </SlideOver>
  );
}
