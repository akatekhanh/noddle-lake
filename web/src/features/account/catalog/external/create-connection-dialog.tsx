"use client";

import { useState } from "react";
import { Field, Input, Select, Textarea, useToast } from "@/components/kit";
import type { ConnectionType } from "@/lib/api/types";
import { CONNECTION_TYPES, connectionOptions, plainOptionSpecs, secretOptionSpecs } from "./connection-options";
import { ConnectionSecretFields } from "./connection-secret-fields";
import { FormDialog, NAME_ERROR, SECURABLE_NAME } from "./form-dialog";
import { useCreateConnection, usePutConnectionSecrets, useSecretWorkspaces, type AttachedWorkspace } from "./queries";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCreated: (name: string) => void;
  /** Workspaces attached to the metastore (MetastoreInfo.workspaces). */
  attached: AttachedWorkspace[];
};

/**
 * Needs CREATE CONNECTION on the metastore. Two calls: createConnection with
 * the non-secret options (the metastore refuses secret ones), then
 * putConnectionSecrets with the secret ones (password, API key) to the query
 * gateway of the chosen workspace's data plane. When the second call fails
 * the connection exists without its secret: the dialog says so and offers
 * Set secret again with the same values.
 */
export function CreateConnectionDialog({ open, onOpenChange, onCreated, attached }: Props) {
  const [name, setName] = useState("");
  const [type, setType] = useState<ConnectionType>("POSTGRESQL");
  const [values, setValues] = useState<Record<string, string>>({});
  const [comment, setComment] = useState("");
  const [workspace, setWorkspace] = useState("");
  const [touched, setTouched] = useState(false);
  /** Set once createConnection succeeded but putConnectionSecrets did not. */
  const [created, setCreated] = useState<string | null>(null);
  const create = useCreateConnection();
  const putSecrets = usePutConnectionSecrets();
  const secretWs = useSecretWorkspaces(attached);
  const { toast } = useToast();
  const hasSecrets = secretOptionSpecs(type).length > 0;
  const canStoreSecrets = secretWs.workspaces.length > 0 || secretWs.isPending;
  const target = workspace || secretWs.workspaces[0]?.name || "";
  const built = connectionOptions(type, values, canStoreSecrets);
  const errors = {
    name: touched && !SECURABLE_NAME.test(name.trim()) ? NAME_ERROR : null,
    options: touched && "missing" in built ? `Enter the ${built.missing.toLowerCase()}.` : null,
  };

  const reset = () => {
    setName("");
    setType("POSTGRESQL");
    setValues({});
    setComment("");
    setWorkspace("");
    setTouched(false);
    setCreated(null);
    create.reset();
    putSecrets.reset();
    onOpenChange(false);
  };

  /** Dismissed by the user: a connection created without its secret still opens. */
  const close = (next: boolean) => {
    if (next) return onOpenChange(true);
    const orphan = created;
    reset();
    if (orphan) onCreated(orphan);
  };

  const finish = (connection: string, title: string) => {
    toast({ title });
    reset();
    onCreated(connection);
  };

  const storeSecrets = (connection: string, secrets: Record<string, string>) =>
    putSecrets.mutate(
      { workspace: target, name: connection, secrets },
      {
        onSuccess: () => finish(connection, `Connection ${connection} created. Its secret options are stored in the data plane of ${target}.`),
        onError: () => setCreated(connection),
      },
    );

  const submit = () => {
    setTouched(true);
    if (created) {
      // Retry the secret step only: the connection exists.
      if ("missing" in built) return;
      storeSecrets(created, built.secrets);
      return;
    }
    if (!SECURABLE_NAME.test(name.trim()) || "missing" in built) return;
    const secrets = built.secrets;
    create.mutate(
      { name: name.trim(), connection_type: type, options: built.options, comment: comment.trim() || undefined },
      {
        onSuccess: (connection) => {
          const connectionName = connection.name ?? name.trim();
          if (Object.keys(secrets).length > 0 && target) {
            storeSecrets(connectionName, secrets);
            return;
          }
          finish(connectionName, `Connection ${connectionName} created.`);
        },
      },
    );
  };

  const locked = created !== null;
  return (
    <FormDialog
      open={open}
      onOpenChange={close}
      title="Create connection"
      description="You become its owner. Non-secret options go to the metastore; secret options go to a workspace's data plane and are never shown again."
      pending={create.isPending || putSecrets.isPending}
      error={create.error ?? putSecrets.error}
      dirty={name !== "" || Object.values(values).some((v) => v !== "")}
      submitLabel={locked ? "Set secret" : "Create"}
      onSubmit={submit}
    >
      {locked ? (
        <p role="status" className="text-xs text-foreground">
          Connection <span className="font-medium text-ink">{created}</span> was created without its secret options: storing them in the data plane failed.
          Set the secret again, or close and use Set secret on the connection later.
        </p>
      ) : null}
      <Field id="conn-name" label="Name" error={errors.name}>
        <Input id="conn-name" value={name} disabled={locked} onChange={(event) => setName(event.target.value)} aria-invalid={errors.name ? true : undefined} />
      </Field>
      <Field id="conn-type" label="Type">
        <Select
          id="conn-type"
          aria-label="Type"
          value={type}
          disabled={locked}
          onValueChange={(value) => {
            setType(value as ConnectionType);
            setValues({});
          }}
          options={CONNECTION_TYPES}
        />
      </Field>
      {plainOptionSpecs(type).map((spec) => (
        <Field key={`${type}:${spec.key}`} id={`conn-${spec.key}`} label={spec.label} hint={spec.optional ? "Optional." : undefined}>
          <Input
            id={`conn-${spec.key}`}
            autoComplete="off"
            disabled={locked}
            placeholder={spec.placeholder}
            value={values[spec.key] ?? ""}
            onChange={(event) => setValues((current) => ({ ...current, [spec.key]: event.target.value }))}
          />
        </Field>
      ))}
      {hasSecrets && canStoreSecrets ? (
        <ConnectionSecretFields
          idPrefix="conn"
          type={type}
          workspaces={secretWs.workspaces}
          workspace={target}
          onWorkspaceChange={setWorkspace}
          values={values}
          onValueChange={(key, value) => setValues((current) => ({ ...current, [key]: value }))}
        />
      ) : null}
      {hasSecrets && !canStoreSecrets ? (
        <p className="text-xs text-muted">
          Secret options live in a workspace&apos;s data plane, and you are not a member of any workspace attached to this metastore. Create the connection
          now and use Set secret on it after you join one.
        </p>
      ) : null}
      {errors.options ? (
        <p role="alert" className="text-xs text-destructive">
          {errors.options}
        </p>
      ) : null}
      <Field id="conn-comment" label="Comment" hint="Optional.">
        <Textarea id="conn-comment" rows={2} disabled={locked} value={comment} onChange={(event) => setComment(event.target.value)} />
      </Field>
    </FormDialog>
  );
}
