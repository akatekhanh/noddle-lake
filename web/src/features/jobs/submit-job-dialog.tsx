"use client";

import { useState } from "react";
import { Button, Dialog, ErrorBanner, Field, Select, Textarea, useToast } from "@/components/kit";
import { useCatalogs } from "@/features/catalog/queries";
import { message } from "@/lib/api/errors";
import { useSession } from "@/lib/session/session-context";
import { useSubmitSqlJob } from "./queries";

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

/** Queues a sql job (payload {catalog, sql}); the caller becomes owner and run-as. */
export function SubmitJobDialog({ open, onOpenChange }: Props) {
  const { principal } = useSession();
  const catalogs = useCatalogs();
  const submit = useSubmitSqlJob();
  const { toast } = useToast();
  const [catalog, setCatalog] = useState("");
  const [sql, setSql] = useState("");
  const [touched, setTouched] = useState(false);
  const catalogError = touched && catalog === "" ? "Pick the catalog the SQL works in." : null;
  const sqlError = touched && sql.trim() === "" ? "Enter the SQL to run." : null;

  const close = (next: boolean) => {
    if (!next) {
      setCatalog("");
      setSql("");
      setTouched(false);
      submit.reset();
    }
    onOpenChange(next);
  };

  const send = () => {
    setTouched(true);
    if (catalog === "" || sql.trim() === "") return;
    submit.mutate(
      { catalog, sql: sql.trim() },
      {
        onSuccess: () => {
          toast({ title: message("job_queued") });
          close(false);
        },
      },
    );
  };

  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title="Submit SQL job"
      description="Queued now; a data-plane agent picks it up and runs it with DuckDB."
      dismissible={sql === ""}
      footer={
        <>
          <Button onClick={() => close(false)}>Cancel</Button>
          <Button variant="primary" loading={submit.isPending} onClick={send}>
            Submit
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          send();
        }}
      >
        <Field id="job-catalog" label="Catalog" error={catalogError} hint="Attached as lake: refer to tables as lake.<schema>.<table>.">
          <Select
            id="job-catalog"
            aria-label="Catalog"
            value={catalog}
            onValueChange={setCatalog}
            placeholder={catalogs.isPending ? "Loading catalogs..." : "Pick a catalog"}
            options={(catalogs.data ?? []).map((c) => ({ value: c.name, label: c.name }))}
          />
        </Field>
        <Field id="job-sql" label="SQL" error={sqlError}>
          <Textarea
            id="job-sql"
            mono
            rows={8}
            spellCheck={false}
            placeholder="CREATE TABLE lake.sales.orders AS SELECT 1 AS id"
            value={sql}
            onChange={(event) => setSql(event.target.value)}
            aria-invalid={sqlError ? true : undefined}
          />
        </Field>
        <p className="rounded-md bg-parchment/50 px-3 py-2 text-xs text-foreground">
          Runs as you (<span className="font-medium text-ink">{principal}</span>). Every table it reads or writes is checked against your privileges,
          not the agent&apos;s; you become the job&apos;s owner.
        </p>
        {catalogs.error ? <ErrorBanner error={catalogs.error} onRetry={() => void catalogs.refetch()} /> : null}
        {submit.error ? <ErrorBanner error={submit.error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
