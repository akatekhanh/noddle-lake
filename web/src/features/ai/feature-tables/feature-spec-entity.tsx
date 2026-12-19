"use client";

import { Field, Select } from "@/components/kit";
import { useFeatureSpecs } from "./queries";

type Props = { id: string; label: string; value: string; error?: string; onChange: (spec: string) => void };

/**
 * The served entity fields of a feature spec (serving endpoint editor):
 * specs the caller may browse; one seen through READ METADATA only is shown
 * disabled, since the endpoint's creator needs EXECUTE on it.
 */
export function FeatureSpecEntityFields({ id, label, value, error, onChange }: Props) {
  const specs = useFeatureSpecs();
  const options = (specs.data ?? []).map((s) => ({
    value: s.full_name,
    label: s.full_name,
    disabled: Boolean(s.browse_only),
    hint: s.browse_only ? "needs EXECUTE" : `${s.outputs.length} outputs`,
  }));
  return (
    <Field
      id={`${id}-spec`}
      label="Feature spec"
      hint="EXECUTE on it is checked as you, the endpoint's creator; calls look up its online tables with your rights. Callers need CAN_QUERY."
      error={error ?? (specs.error ? "The feature specs could not be loaded; close and reopen to retry." : undefined)}
    >
      <Select
        id={`${id}-spec`}
        aria-label={`${label} feature spec`}
        value={value}
        onValueChange={onChange}
        placeholder={specs.isPending ? "Loading..." : options.length === 0 ? "No feature specs" : "Pick a feature spec"}
        options={options}
      />
    </Field>
  );
}
