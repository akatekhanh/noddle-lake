"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { Button, Dialog, ErrorBanner } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import type { QaDefinition } from "../api";
import { AssetsEditor } from "../curate/assets-editor";
import { SettingsFields } from "../curate/settings-fields";
import { cleanDefinition, definitionProblems, newDefinition } from "../model";
import { useCreateQaSpace } from "../queries";

/** New space: title, description, warehouse, chat endpoint and assets; the creator becomes its owner and lands on it. */
export function CreateSpaceDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const create = useCreateQaSpace();
  const [def, setDef] = useState<QaDefinition>(() => newDefinition());
  const problems = definitionProblems(def);
  const close = (next: boolean) => {
    if (!next) {
      setDef(newDefinition());
      create.reset();
    }
    onOpenChange(next);
  };
  const submit = () => {
    if (problems.length > 0) return;
    create.mutate(cleanDefinition(def), { onSuccess: (space) => router.push(`${root}/qa/${space.id}`) });
  };
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      size="lg"
      title="New Q&A space"
      description="People ask questions in plain language; answers are SQL over the data you add here, run with each asker's own access."
      footer={
        <>
          <Button variant="ghost" onClick={() => close(false)}>
            Cancel
          </Button>
          <Button variant="primary" loading={create.isPending} disabled={problems.length > 0} onClick={submit}>
            Create space
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-5">
        {create.error ? <ErrorBanner error={create.error} onDismiss={() => create.reset()} /> : null}
        <SettingsFields def={def} onChange={setDef} idPrefix="qa-new" />
        <section className="flex flex-col gap-2">
          <h3 className="text-body font-medium text-ink">Data</h3>
          <AssetsEditor assets={def.assets ?? []} onChange={(assets) => setDef({ ...def, assets })} />
        </section>
      </div>
    </Dialog>
  );
}
