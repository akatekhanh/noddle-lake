"use client";

import { useState } from "react";
import { Button, ErrorBanner, Field, Input, Select, SlideOver, Textarea, useToast } from "@/components/kit";
import { isApiError } from "@/lib/api/errors";
import type { ColumnInfo, TablePolicies } from "@/lib/api/types";
import { usePolicyMutation } from "../queries";
import { ExpressionHint } from "./expression-hint";

export type EditorTarget = { kind: "row-filter" } | { kind: "mask"; column: string | null };

type Props = {
  target: EditorTarget | null;
  onClose: () => void;
  table: string;
  policies: TablePolicies;
  columns: ColumnInfo[] | undefined;
};

/** Right slide-over that sets a row filter or one column mask. */
export function PolicyEditor({ target, ...rest }: Props) {
  if (!target) return null;
  const key = target.kind === "row-filter" ? "row-filter" : `mask:${target.column ?? ""}`;
  return <EditorPanel key={key} target={target} {...rest} />;
}

function EditorPanel({ target, onClose, table, policies, columns }: Props & { target: EditorTarget }) {
  const existing =
    target.kind === "row-filter" ? policies.row_filter : policies.column_masks.find((m) => m.column === target.column) ?? null;
  const [expression, setExpression] = useState(existing?.expression ?? "");
  const [column, setColumn] = useState(target.kind === "mask" ? target.column ?? "" : "");
  const [touched, setTouched] = useState(false);
  const mutation = usePolicyMutation(table);
  const { toast } = useToast();

  const isMask = target.kind === "mask";
  const isNewMask = isMask && target.column === null;
  const free = (columns ?? []).filter((c) => !policies.column_masks.some((m) => m.column === c.name));
  const dirty = expression !== (existing?.expression ?? "") || (isNewMask && column !== "");

  // Server validation of the expression shows under the field; other failures as a banner.
  const serverFieldError =
    isApiError(mutation.error) && mutation.error.code === "INVALID_PARAMETER_VALUE" ? mutation.error.detail : null;
  const expressionError = touched && expression.trim() === "" ? "Enter an expression." : serverFieldError;
  const columnError = touched && isMask && column.trim() === "" ? "Choose a column." : null;

  const save = () => {
    setTouched(true);
    if (expression.trim() === "" || (isMask && column.trim() === "")) return;
    const change = isMask
      ? { kind: "set-mask" as const, column: column.trim(), expression: expression.trim() }
      : { kind: "set-row-filter" as const, expression: expression.trim() };
    mutation.mutate(change, {
      onSuccess: () => {
        toast({ title: isMask ? `Mask on ${column.trim()} saved.` : "Row filter saved." });
        onClose();
      },
    });
  };

  const title = isMask ? (isNewMask ? "Add column mask" : `Mask on ${target.column}`) : existing ? "Edit row filter" : "Add row filter";

  return (
    <SlideOver
      open
      onOpenChange={(open) => !open && onClose()}
      title={title}
      subtitle={table}
      expandable
      dirty={dirty}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" loading={mutation.isPending} onClick={save}>
            Save
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        {isNewMask ? (
          <Field id="mask-column" label="Column" hint="One mask per column; masked columns are not offered." error={columnError}>
            {columns ? (
              <Select
                id="mask-column"
                value={column}
                onValueChange={setColumn}
                placeholder="Choose a column"
                options={free.map((c) => ({ value: c.name ?? "", label: `${c.name} (${c.type_text ?? c.type_name})` }))}
              />
            ) : (
              <Input id="mask-column" value={column} onChange={(event) => setColumn(event.target.value)} />
            )}
          </Field>
        ) : null}
        <Field
          id="policy-expression"
          label={isMask ? "Mask expression" : "Filter expression"}
          hint={isMask ? "Must have the column's type." : "A boolean expression over this table's columns."}
          error={expressionError}
        >
          <Textarea
            id="policy-expression"
            mono
            rows={6}
            spellCheck={false}
            value={expression}
            onChange={(event) => setExpression(event.target.value)}
            aria-invalid={expressionError ? true : undefined}
            aria-describedby={expressionError ? "policy-expression-error" : undefined}
          />
        </Field>
        {mutation.error && !serverFieldError ? <ErrorBanner error={mutation.error} /> : null}
        <ExpressionHint kind={isMask ? "mask" : "row-filter"} />
      </form>
    </SlideOver>
  );
}
