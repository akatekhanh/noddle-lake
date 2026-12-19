"use client";

import { Gauge, ShieldCheck, Activity } from "lucide-react";
import { useState } from "react";
import { Button, Card, ErrorBanner, Field, Select, Textarea, useToast } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import type { PiiMode, ServingEndpoint } from "@/lib/api/endpoints/ai";
import { useUpdateServingConfig } from "../queries";
import { Check } from "../shared/check";
import { gatewayDraft, hasGatewayErrors, parseKeywords, validateGateway, withGateway, type GatewayDraft } from "./gateway-form";
import { LimitsEditor } from "./limits-editor";
import { MANAGE_REASON, PII_LABEL } from "./model";
import { ReadOnlyNote } from "./read-only-note";

const PII_MODES: PiiMode[] = ["none", "block", "mask"];

/**
 * Rate limits and guardrails of one endpoint (business-spec ai.ai_gateway):
 * rate limits by endpoint, caller, user, group or service principal, usage
 * tracking, payload logging and guardrails. Read-only below CAN_MANAGE.
 * Saving sends the whole config with everything else as it is.
 */
export function GatewayTab({ endpoint, canManage }: { endpoint: ServingEndpoint; canManage: boolean }) {
  // Remount when the saved config changes so the form shows what the server holds.
  return <GatewayForm key={JSON.stringify(endpoint.config)} endpoint={endpoint} canManage={canManage} />;
}

function GatewayForm({ endpoint, canManage }: { endpoint: ServingEndpoint; canManage: boolean }) {
  const [draft, setDraft] = useState<GatewayDraft>(() => gatewayDraft(endpoint.config));
  const [touched, setTouched] = useState(false);
  const update = useUpdateServingConfig(endpoint.name);
  const { toast } = useToast();
  const errors = validateGateway(draft);
  const readOnly = !canManage;
  const keywordCount = parseKeywords(draft.keywords).length;

  const save = () => {
    setTouched(true);
    if (hasGatewayErrors(errors)) return;
    update.mutate(withGateway(endpoint.config, draft), { onSuccess: () => toast({ title: `Gateway settings of ${endpoint.name} saved.` }) });
  };

  return (
    <form
      className="flex flex-col gap-4"
      aria-label="Gateway settings"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
    >
      {readOnly ? <ReadOnlyNote /> : null}
      <Card
        title="Rate limits"
        icon={Gauge}
        count={draft.limits.length}
        description="Calls or tokens a minute. Past a limit the gateway answers 429 RESOURCE_EXHAUSTED with Retry-After. A user or service principal limit replaces its per-caller bucket."
      >
        <LimitsEditor rows={draft.limits} errors={touched ? errors : {}} disabled={readOnly} onChange={(limits) => setDraft((d) => ({ ...d, limits }))} />
      </Card>
      <Card title="Tracking and logging" icon={Activity}>
        <div className="flex flex-col gap-3">
          <Check
            id="usage-tracking"
            label="Usage tracking"
            disabled={readOnly}
            checked={draft.usageTracking}
            onChange={(usageTracking) => setDraft((d) => ({ ...d, usageTracking }))}
            hint="Caller, tokens, latency and status per request (counts only) for the Usage tab and system tables."
          />
          <Check
            id="payload-logging"
            label="Payload logging"
            disabled={readOnly}
            checked={draft.payloadLogging}
            onChange={(payloadLogging) => setDraft((d) => ({ ...d, payloadLogging }))}
            hint="Prompts and answers go only to system.ai.gateway_requests in this workspace's own lake, never to the control plane. For a table of your own, use Inference table."
          />
        </div>
      </Card>
      <Card title="Guardrails" icon={ShieldCheck} description="Applied by the gateway to requests and answers; a blocked request is PERMISSION_DENIED with the guardrail's name.">
        <div className="flex flex-col gap-3">
          <Field id="blocked-keywords" label="Blocked keywords" hint={`One keyword or phrase per line, case-insensitive. ${keywordCount} set.`}>
            <Textarea id="blocked-keywords" rows={4} disabled={readOnly} value={draft.keywords} onChange={(e) => setDraft((d) => ({ ...d, keywords: e.target.value }))} />
          </Field>
          <Field id="pii-mode" label="Personal data (PII)">
            <Select id="pii-mode" aria-label="PII handling" disabled={readOnly} value={draft.pii} onValueChange={(pii) => setDraft((d) => ({ ...d, pii: pii as PiiMode }))} options={PII_MODES.map((m) => ({ value: m, label: PII_LABEL[m] }))} />
          </Field>
        </div>
      </Card>
      {update.error ? <ErrorBanner error={update.error} /> : null}
      {touched && hasGatewayErrors(errors) ? <p className="text-right text-xs text-destructive">Fix the marked rate limits to save.</p> : null}
      <div className="flex justify-end gap-2">
        {readOnly ? null : <Button onClick={() => setDraft(gatewayDraft(endpoint.config))}>Reset</Button>}
        <GatedButton allowed={canManage} reason={MANAGE_REASON} type="submit" variant="primary" loading={update.isPending}>
          Save gateway settings
        </GatedButton>
      </div>
    </form>
  );
}
