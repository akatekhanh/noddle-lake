"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Select, useToast } from "@/components/kit";
import type { ModelAlias, ModelVersion } from "@/lib/api/types";
import { useSetModelAlias } from "./queries";

type Props = {
  model: string;
  aliases: ModelAlias[];
  versions: ModelVersion[];
  /** Preset alias when moving an existing one. */
  initialAlias?: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
};

const ALIAS = /^[A-Za-z_][A-Za-z0-9_-]*$/;

/** Points an alias at a version; an alias that exists moves. Needs MANAGE on the model. */
export function AliasDialog({ model, aliases, versions, initialAlias = "", open, onOpenChange }: Props) {
  const [alias, setAlias] = useState(initialAlias);
  const [version, setVersion] = useState("");
  const [touched, setTouched] = useState(false);
  const set = useSetModelAlias(model);
  const { toast } = useToast();
  const chosen = version || String(versions[0]?.version ?? "");
  const existing = aliases.find((a) => a.alias_name === alias.trim());
  const aliasError = touched && !ALIAS.test(alias.trim()) ? "Enter an alias: letters, digits, _ and -." : null;

  const close = (next: boolean) => {
    if (!next) {
      setAlias(initialAlias);
      setVersion("");
      setTouched(false);
      set.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!ALIAS.test(alias.trim()) || chosen === "") return;
    set.mutate(
      { alias: alias.trim(), version: Number(chosen) },
      {
        onSuccess: () => {
          toast({ title: `@${alias.trim()} now points at version ${chosen}.` });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title={initialAlias ? "Move alias" : "Set alias"}
      description="Callers that load the model by alias get the version it points at."
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={set.isPending} onClick={submit} disabled={versions.length === 0}>
            {existing ? "Move alias" : "Set alias"}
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
        <Field id="alias-name" label="Alias" hint="For example champion or staging." error={aliasError}>
          <Input id="alias-name" list="alias-names" value={alias} onChange={(event) => setAlias(event.target.value)} aria-invalid={aliasError ? true : undefined} />
          <datalist id="alias-names">
            {aliases.map((a) => (
              <option key={a.alias_name} value={a.alias_name} />
            ))}
          </datalist>
        </Field>
        <Field id="alias-version" label="Version">
          <Select
            id="alias-version"
            aria-label="Version"
            value={chosen}
            onValueChange={setVersion}
            options={versions.map((v) => ({ value: String(v.version), label: `Version ${v.version} (${v.status.toLowerCase().replaceAll("_", " ")})` }))}
          />
        </Field>
        {existing && String(existing.version_num) !== chosen ? (
          <p className="text-xs text-foreground">
            Moves @{existing.alias_name} from version {existing.version_num} to version {chosen}.
          </p>
        ) : null}
        {versions.length === 0 ? <p className="text-xs text-muted">The model has no versions yet.</p> : null}
        {set.error ? <ErrorBanner error={set.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
