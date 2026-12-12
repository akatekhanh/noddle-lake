"use client";

import { Plus, Trash2 } from "lucide-react";
import { Button, Card, Input, Select } from "@/components/kit";
import type { WorkflowParameter, WorkflowParameterType } from "@/lib/api/endpoints/workflows";
import { PARAMETER_TYPES } from "../model";

type Props = {
  parameters: WorkflowParameter[];
  onChange: (parameters: WorkflowParameter[]) => void;
  errors?: Record<number, string>;
};

const NO_DEFAULT = "__none";

function DefaultInput({ parameter, index, onChange }: { parameter: WorkflowParameter; index: number; onChange: (value: string) => void }) {
  const label = `Default of parameter ${index + 1}`;
  if (parameter.type === "boolean") {
    return (
      <Select
        aria-label={label}
        size="sm"
        value={parameter.default || NO_DEFAULT}
        onValueChange={(value) => onChange(value === NO_DEFAULT ? "" : value)}
        options={[
          { value: NO_DEFAULT, label: "No default" },
          { value: "true", label: "true" },
          { value: "false", label: "false" },
        ]}
      />
    );
  }
  const placeholder: Record<WorkflowParameterType, string> = {
    string: "No default",
    long: "42",
    double: "0.5",
    boolean: "",
    date: "2026-12-01",
    timestamp: "2026-12-01T06:00:00Z",
  };
  return <Input aria-label={label} className="h-7 text-xs" placeholder={placeholder[parameter.type]} value={parameter.default ?? ""} onChange={(event) => onChange(event.target.value)} />;
}

/** Typed key-value parameters with defaults; tasks bind them as :name literals, never by concatenation. */
export function ParametersPanel({ parameters, onChange, errors }: Props) {
  const update = (index: number, patch: Partial<WorkflowParameter>) => onChange(parameters.map((p, i) => (i === index ? { ...p, ...patch } : p)));
  return (
    <Card
      title="Parameters"
      description="Typed values with defaults, overridable per run; SQL tasks bind them as :name literals."
      actions={
        <Button size="sm" icon={Plus} onClick={() => onChange([...parameters, { name: "", type: "string", default: null }])}>
          Add parameter
        </Button>
      }
    >
      {parameters.length === 0 ? (
        <p className="text-xs text-muted">No parameters.</p>
      ) : (
        <ul className="flex flex-col gap-2" aria-label="Parameters">
          {parameters.map((parameter, index) => (
            <li key={index} className="flex flex-col gap-1">
              <div className="grid grid-cols-[minmax(0,1fr)_7.5rem_minmax(0,1fr)_auto] items-center gap-2">
                <Input
                  aria-label={`Name of parameter ${index + 1}`}
                  className="h-7 font-mono text-xs"
                  placeholder="name"
                  value={parameter.name}
                  aria-invalid={errors?.[index] ? true : undefined}
                  onChange={(event) => update(index, { name: event.target.value })}
                />
                <Select
                  aria-label={`Type of parameter ${index + 1}`}
                  size="sm"
                  value={parameter.type}
                  onValueChange={(type) => update(index, { type: type as WorkflowParameterType, default: null })}
                  options={PARAMETER_TYPES.map((t) => ({ value: t, label: t }))}
                />
                <DefaultInput parameter={parameter} index={index} onChange={(value) => update(index, { default: value })} />
                <Button
                  size="sm"
                  variant="ghost"
                  iconOnly
                  icon={Trash2}
                  aria-label={`Remove parameter ${parameter.name || index + 1}`}
                  onClick={() => onChange(parameters.filter((_, i) => i !== index))}
                />
              </div>
              {errors?.[index] ? (
                <p role="alert" className="text-xs text-destructive">
                  {errors[index]}
                </p>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
