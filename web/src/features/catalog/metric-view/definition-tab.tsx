"use client";

import { RotateCcw, Save } from "lucide-react";
import { useId, useMemo, useRef, useState } from "react";
import { Button, Card, ErrorBanner, useToast } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import type { Access } from "@/features/permissions/use-access";
import { isApiError } from "@/lib/api/errors";
import type { MetricView } from "@/lib/api/endpoints/metric-views";
import { PreviewPanel } from "./preview-panel";
import { useUpdateMetricView } from "./queries";
import { editorProblems, useDefinitionCheck, ValidationSummary } from "./validation";
import { YamlEditor, type YamlEditorHandle } from "./yaml/yaml-editor";

type Props = { view: MetricView; access: Access };

/** Why Save is not possible, or "" when it is. */
export function saveReason(access: Access): string {
  if (access.can.manage) return "";
  if (!access.known && !access.browseOnly) return access.missing("MANAGE") ?? "";
  return `Editing the definition needs MANAGE on table ${access.fullName} (its owner holds it). ${access.ask}`;
}

/** A refused save as an access cue: which privileges the change needs, never the raw server text. */
export function RefusedChange({ fullName, ask }: { fullName: string; ask: string }) {
  return (
    <div role="alert" className="rounded-md border border-border bg-subtle px-3 py-2 text-xs leading-5">
      <p className="font-semibold text-ink">You can&apos;t save this definition</p>
      <p className="text-foreground">
        It needs MANAGE on table {fullName} and SELECT on every table the new definition reads. {ask}
      </p>
    </div>
  );
}

/**
 * Definition tab: the YAML in an editor, checked as you type (problems
 * listed with their YAML path and marked on their lines), Save (MANAGE),
 * and a Preview of the saved definition on a SQL warehouse. Without MANAGE
 * the editor is read only and Save is disabled with the reason.
 */
export function DefinitionTab({ view, access }: Props) {
  const [draft, setDraft] = useState(view.definition);
  const editor = useRef<YamlEditorHandle>(null);
  const summaryId = useId();
  const { toast } = useToast();
  const update = useUpdateMetricView(view.full_name);
  const reason = saveReason(access);
  const canEdit = reason === "";
  const dirty = draft !== view.definition;
  const check = useDefinitionCheck(draft, canEdit);
  const invalid = check.validation !== undefined && !check.validation.valid;
  const markers = useMemo(() => (canEdit ? editorProblems(check.problems) : []), [canEdit, check.problems]);

  const save = () =>
    update.mutate(
      { definition: draft },
      {
        onSuccess: (saved) => {
          setDraft(saved.definition);
          toast({ title: `Saved ${saved.full_name}.` });
        },
      },
    );

  return (
    <div className="flex flex-col gap-4">
      <Card
        title="Definition"
        description={canEdit ? "YAML: source, filter, joins, dimensions and measures. Checked as you type; saving checks the sources and your SELECT on them." : "Read only."}
        actions={
          <div className="flex items-center gap-2">
            {dirty && canEdit ? (
              <Button size="sm" icon={RotateCcw} onClick={() => setDraft(view.definition)} disabled={update.isPending}>
                Reset
              </Button>
            ) : null}
            <GatedButton
              allowed={canEdit}
              reason={reason}
              size="sm"
              variant="primary"
              icon={Save}
              loading={update.isPending}
              disabled={!dirty || invalid || check.checking}
              onClick={save}
            >
              Save
            </GatedButton>
          </div>
        }
      >
        <div className="flex flex-col gap-3">
          <YamlEditor
            value={draft}
            onChange={(text) => {
              setDraft(text);
              if (update.error) update.reset();
            }}
            label="Metric view definition"
            readOnly={!canEdit}
            problems={markers}
            describedBy={summaryId}
            editorRef={editor}
          />
          {canEdit ? <ValidationSummary id={summaryId} check={check} empty={draft.trim() === ""} onReveal={(line) => editor.current?.revealLine(line)} /> : null}
          {update.error ? (
            isApiError(update.error) && update.error.code === "PERMISSION_DENIED" ? (
              <RefusedChange fullName={view.full_name} ask={access.ask} />
            ) : (
              <ErrorBanner error={update.error} onDismiss={() => update.reset()} />
            )
          ) : null}
        </div>
      </Card>
      <PreviewPanel fullName={view.full_name} spec={view.spec} access={access} />
    </div>
  );
}
