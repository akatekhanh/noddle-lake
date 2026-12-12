"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Input, Textarea, useToast } from "@/components/kit";
import { useObjectHref } from "../use-catalog-href";
import { NAME_PATTERN, parseParams } from "./format";
import { useCreateFunction } from "./queries";

type Props = { catalog: string; schema: string; open: boolean; onOpenChange: (open: boolean) => void };

/** A SQL function (routine_body SQL). Needs CREATE FUNCTION on the schema. */
export function CreateFunctionDialog({ catalog, schema, open, onOpenChange }: Props) {
  const [name, setName] = useState("");
  const [params, setParams] = useState("");
  const [returns, setReturns] = useState("");
  const [body, setBody] = useState("");
  const [touched, setTouched] = useState(false);
  const create = useCreateFunction(catalog, schema);
  const router = useRouter();
  const objectHref = useObjectHref();
  const { toast } = useToast();
  const parsed = parseParams(params);
  const errors = {
    name: touched && !NAME_PATTERN.test(name.trim()) ? "Enter a name: letters, digits and underscores." : null,
    params: touched && parsed === null ? "Write parameters as name TYPE, separated by commas." : null,
    returns: touched && returns.trim() === "" ? "Enter the return type, e.g. STRING." : null,
    body: touched && body.trim() === "" ? "Enter the SQL expression the function returns." : null,
  };

  const close = (next: boolean) => {
    if (!next) {
      setName("");
      setParams("");
      setReturns("");
      setBody("");
      setTouched(false);
      create.reset();
    }
    onOpenChange(next);
  };

  const submit = () => {
    setTouched(true);
    if (!NAME_PATTERN.test(name.trim()) || parsed === null || returns.trim() === "" || body.trim() === "") return;
    create.mutate(
      { name: name.trim(), input_params: parsed, data_type: returns.trim().toUpperCase(), routine_body: "SQL", routine_definition: body.trim() },
      {
        onSuccess: (fn) => {
          toast({ title: `Function ${fn.full_name ?? fn.name} created.` });
          close(false);
          router.push(objectHref(catalog, schema, fn.name ?? name.trim(), "function"));
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Create function"
      description={`A SQL function in ${catalog}.${schema}. You become its owner; callers need EXECUTE.`}
      dismissible={name === "" && params === "" && returns === "" && body === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={create.isPending} onClick={submit}>
            Create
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
        <Field id="function-name" label="Name" error={errors.name}>
          <Input id="function-name" value={name} onChange={(event) => setName(event.target.value)} aria-invalid={errors.name ? true : undefined} />
        </Field>
        <Field id="function-params" label="Parameters" hint="Optional, e.g. region STRING, amount DOUBLE." error={errors.params}>
          <Input id="function-params" className="font-mono" value={params} onChange={(event) => setParams(event.target.value)} />
        </Field>
        <Field id="function-returns" label="Returns" error={errors.returns}>
          <Input id="function-returns" className="font-mono" placeholder="STRING" value={returns} onChange={(event) => setReturns(event.target.value)} />
        </Field>
        <Field id="function-body" label="Definition" hint="One SQL expression over the parameters." error={errors.body}>
          <Textarea id="function-body" mono rows={4} value={body} onChange={(event) => setBody(event.target.value)} />
        </Field>
        {create.error ? <ErrorBanner error={create.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
