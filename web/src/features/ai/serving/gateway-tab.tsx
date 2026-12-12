"use client";

import { useState } from "react";
import { Button, Card, ErrorBanner, Field, Input, Select, Textarea, useToast } from "@/components/kit";
import type { PiiMode, ServingEndpoint } from "@/lib/api/endpoints/ai";
import { useUpdateServingConfig } from "../queries";
import { Check } from "../shared/check";
import { gatewayDraft, LIMIT_KEYS, LIMIT_LABEL, parseKeywords, validateGateway, withGateway, type GatewayDraft, type LimitKey } from "./gateway-form";
import { PII_LABEL } from "./model";

const PII_MODES: PiiMode[] = ["none", "block", "mask"];

/**
 * AI gateway settings of one endpoint (business-spec ai.ai_gateway): rate
 * limits, usage tracking, payload logging and guardrails. Read-only below
 * CAN_MANAGE. Saving sends the whole config with the served entities as
 * they are.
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
  const shown = touched ? errors : {};
  const readOnly = !canManage;
  const setLimit = (key: LimitKey, field: "calls" | "tokens", value: string) =>
    setDraft((d) => ({ ...d, limits: { ...d.limits, [key]: { ...d.limits[key], [field]: value } } }));
  const keywordCount = parseKeywords(draft.keywords).length;

  const save = () => {
    setTouched(true);
    if (Object.keys(errors).length > 0) return;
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
      {readOnly ? <p className="text-xs text-muted">You see these settings with CAN_VIEW; changing them needs CAN_MANAGE on the endpoint.</p> : null}
      <Card title="Rate limits" description="Requests or tokens a minute; past a limit the gateway answers RESOURCE_EXHAUSTED. Empty means no limit.">
        <div className="flex flex-col gap-3">
          {LIMIT_KEYS.map((key) => (
            <div key={key} className="grid items-start gap-3 sm:grid-cols-[8rem_1fr_1fr]">
              <span className="text-[13px] font-medium text-foreground sm:pt-6">{LIMIT_LABEL[key]}</span>
              <Field id={`limit-${key}-calls`} label="Calls a minute" error={shown[`${key}.calls`]}>
                <Input id={`limit-${key}-calls`} inputMode="numeric" disabled={readOnly} value={draft.limits[key].calls} aria-invalid={shown[`${key}.calls`] ? true : undefined} onChange={(e) => setLimit(key, "calls", e.target.value)} />
              </Field>
              <Field id={`limit-${key}-tokens`} label="Tokens a minute" error={shown[`${key}.tokens`]}>
                <Input id={`limit-${key}-tokens`} inputMode="numeric" disabled={readOnly} value={draft.limits[key].tokens} aria-invalid={shown[`${key}.tokens`] ? true : undefined} onChange={(e) => setLimit(key, "tokens", e.target.value)} />
              </Field>
            </div>
          ))}
        </div>
      </Card>
      <Card title="Tracking and logging">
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
            hint="Prompts and answers go only to system.ai.gateway_requests in this workspace's own lake, never to the control plane."
          />
        </div>
      </Card>
      <Card title="Guardrails" description="Applied by the gateway to requests and answers; a blocked request is PERMISSION_DENIED with the guardrail's name.">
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
      {readOnly ? null : (
        <div className="flex justify-end gap-2">
          <Button onClick={() => setDraft(gatewayDraft(endpoint.config))}>Reset</Button>
          <Button type="submit" variant="primary" loading={update.isPending}>
            Save gateway settings
          </Button>
        </div>
      )}
    </form>
  );
}
