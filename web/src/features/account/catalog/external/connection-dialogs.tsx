"use client";

import { useState } from "react";
import { Field, Input, Textarea, useToast } from "@/components/kit";
import type { Connection, ConnectionType } from "@/lib/api/types";
import { plainOptionSpecs, secretOptions } from "./connection-options";
import { ConnectionSecretFields } from "./connection-secret-fields";
import { FormDialog } from "./form-dialog";
import { usePutConnectionSecrets, useSecretWorkspaces, useUpdateConnection, type AttachedWorkspace } from "./queries";

type SecretProps = { open: boolean; onOpenChange: (open: boolean) => void; name: string; type: ConnectionType; attached: AttachedWorkspace[] };

/**
 * Set secret (MANAGE on the connection): replaces the connection's secret
 * options in the chosen workspace's data plane (putConnectionSecrets). The
 * values go straight to that data plane's query gateway and are never shown.
 */
export function SetConnectionSecretDialog({ open, onOpenChange, name, type, attached }: SecretProps) {
  const [values, setValues] = useState<Record<string, string>>({});
  const [workspace, setWorkspace] = useState("");
  const [touched, setTouched] = useState(false);
  const put = usePutConnectionSecrets();
  const secretWs = useSecretWorkspaces(attached);
  const { toast } = useToast();
  const target = workspace || secretWs.workspaces[0]?.name || "";
  const built = secretOptions(type, values);
  const noWorkspace = !secretWs.isPending && secretWs.workspaces.length === 0;
  const missing = touched && "missing" in built ? `Enter the ${built.missing.toLowerCase()}.` : null;

  const close = (next: boolean) => {
    if (!next) {
      setValues({});
      setWorkspace("");
      setTouched(false);
      put.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if ("missing" in built || !target) return;
    put.mutate(
      { workspace: target, name, secrets: built.secrets },
      {
        onSuccess: () => {
          toast({ title: `Secret options of ${name} stored in the data plane of ${target}.` });
          close(false);
        },
      },
    );
  };

  return (
    <FormDialog
      open={open}
      onOpenChange={close}
      title="Set secret"
      description={`Replaces the secret options of ${name} in one workspace's data plane. Needs MANAGE on the connection.`}
      pending={put.isPending}
      error={put.error}
      dirty={Object.values(values).some((v) => v !== "")}
      submitLabel="Set secret"
      onSubmit={submit}
    >
      {noWorkspace ? (
        <p role="alert" className="text-xs text-destructive">
          You are not a member of any workspace attached to this metastore; join one to store secrets in its data plane.
        </p>
      ) : (
        <ConnectionSecretFields
          idPrefix="secret"
          type={type}
          workspaces={secretWs.workspaces}
          workspace={target}
          onWorkspaceChange={setWorkspace}
          values={values}
          onValueChange={(key, value) => setValues((current) => ({ ...current, [key]: value }))}
        />
      )}
      {missing ? (
        <p role="alert" className="text-xs text-destructive">
          {missing}
        </p>
      ) : null}
    </FormDialog>
  );
}

type EditProps = { open: boolean; onOpenChange: (open: boolean) => void; connection: Connection };

/**
 * Edit (MANAGE or owner): non-secret options and comment through
 * updateConnection. Secret options are never sent here - the metastore
 * refuses them; Set secret stores them in the data plane. Mount it only
 * while open, so it starts from the connection as it is now.
 */
export function EditConnectionDialog({ open, onOpenChange, connection }: EditProps) {
  const name = connection.name ?? "";
  const type = (connection.connection_type ?? "POSTGRESQL") as ConnectionType;
  const [values, setValues] = useState<Record<string, string>>(() => ({ ...(connection.options ?? {}) }));
  const [comment, setComment] = useState(connection.comment ?? "");
  const [touched, setTouched] = useState(false);
  const update = useUpdateConnection(name);
  const { toast } = useToast();
  const specs = plainOptionSpecs(type);
  const missing = specs.find((spec) => !spec.optional && (values[spec.key] ?? "").trim() === "");

  const close = (next: boolean) => onOpenChange(next);

  const submit = () => {
    setTouched(true);
    if (missing) return;
    const options: Record<string, string> = {};
    for (const spec of specs) {
      const value = (values[spec.key] ?? "").trim();
      if (value !== "") options[spec.key] = value;
    }
    update.mutate(
      { options, comment: comment.trim() },
      {
        onSuccess: () => {
          toast({ title: `Connection ${name} updated.` });
          close(false);
        },
      },
    );
  };

  return (
    <FormDialog
      open={open}
      onOpenChange={close}
      title="Edit connection"
      description="Non-secret options and the comment. Use Set secret for passwords and keys."
      pending={update.isPending}
      error={update.error}
      dirty={touched}
      submitLabel="Save"
      onSubmit={submit}
    >
      {specs.map((spec) => (
        <Field key={spec.key} id={`edit-${spec.key}`} label={spec.label} hint={spec.optional ? "Optional." : undefined}>
          <Input
            id={`edit-${spec.key}`}
            autoComplete="off"
            placeholder={spec.placeholder}
            value={values[spec.key] ?? ""}
            onChange={(event) => {
              setTouched(true);
              setValues((current) => ({ ...current, [spec.key]: event.target.value }));
            }}
          />
        </Field>
      ))}
      {touched && missing ? (
        <p role="alert" className="text-xs text-destructive">
          Enter the {missing.label.toLowerCase()}.
        </p>
      ) : null}
      <Field id="edit-comment" label="Comment" hint="Optional.">
        <Textarea
          id="edit-comment"
          rows={2}
          value={comment}
          onChange={(event) => {
            setTouched(true);
            setComment(event.target.value);
          }}
        />
      </Field>
    </FormDialog>
  );
}
