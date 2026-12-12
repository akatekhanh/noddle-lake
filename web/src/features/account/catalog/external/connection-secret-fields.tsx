"use client";

import { Field, Input, Select } from "@/components/kit";
import type { ConnectionType } from "@/lib/api/types";
import { secretOptionSpecs } from "./connection-options";
import type { AttachedWorkspace } from "./queries";

type Props = {
  idPrefix: string;
  type: ConnectionType;
  /** Workspaces whose data plane can hold the secrets (useSecretWorkspaces). */
  workspaces: AttachedWorkspace[];
  workspace: string;
  onWorkspaceChange: (name: string) => void;
  values: Record<string, string>;
  onValueChange: (key: string, value: string) => void;
};

/**
 * The secret options of a connection type plus the workspace whose data
 * plane stores them. Values are write-only: sent to that data plane's query
 * gateway and never returned. Renders nothing for a type without secrets.
 */
export function ConnectionSecretFields({ idPrefix, type, workspaces, workspace, onWorkspaceChange, values, onValueChange }: Props) {
  const specs = secretOptionSpecs(type);
  if (specs.length === 0) return null;
  return (
    <>
      <Field
        id={`${idPrefix}-workspace`}
        label="Store secrets in"
        hint="The data plane of this workspace keeps them. Set them again from a workspace on another data plane that uses this connection."
      >
        <Select
          id={`${idPrefix}-workspace`}
          aria-label="Store secrets in"
          value={workspace}
          onValueChange={onWorkspaceChange}
          options={workspaces.map((w) => ({ value: w.name, label: w.name }))}
        />
      </Field>
      {specs.map((spec) => (
        <Field key={`${type}:${spec.key}`} id={`${idPrefix}-${spec.key}`} label={spec.label} hint={`Write-only${spec.optional ? ", optional" : ""}: never returned.`}>
          <Input
            id={`${idPrefix}-${spec.key}`}
            type="password"
            autoComplete="new-password"
            value={values[spec.key] ?? ""}
            onChange={(event) => onValueChange(spec.key, event.target.value)}
          />
        </Field>
      ))}
    </>
  );
}
