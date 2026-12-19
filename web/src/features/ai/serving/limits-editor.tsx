"use client";

import { Plus, X } from "lucide-react";
import { Button, Input, Select } from "@/components/kit";
import { LIMIT_HINT, LIMIT_KEYS, LIMIT_LABEL, needsPrincipal, newLimitRow, type GatewayErrors, type LimitKey, type LimitRow } from "./gateway-form";

type Props = {
  rows: LimitRow[];
  /** Errors to show (empty until the first save). */
  errors: GatewayErrors;
  disabled: boolean;
  onChange: (rows: LimitRow[]) => void;
};

const PRINCIPAL_PLACEHOLDER: Partial<Record<LimitKey, string>> = {
  user: "ann@example.com",
  group: "analysts",
  service_principal: "etl-bot",
};

/**
 * Rate limit rows: key (Endpoint, Per caller, User, Group, Service
 * principal), the principal when the key names one, calls and tokens a
 * minute. Empty calls or tokens mean that dimension is not limited.
 */
export function LimitsEditor({ rows, errors, disabled, onChange }: Props) {
  const patch = (id: string, next: Partial<LimitRow>) => onChange(rows.map((row) => (row.id === id ? { ...row, ...next } : row)));
  const add = () => {
    const taken = new Set(rows.map((r) => r.key));
    // Offer the endpoint-wide and per-caller limits first while they are free.
    const key: LimitKey = !taken.has("principal") ? "principal" : !taken.has("endpoint") ? "endpoint" : "user";
    onChange([...rows, newLimitRow({ key })]);
  };

  return (
    <div className="flex flex-col gap-2">
      {rows.length === 0 ? <p className="text-xs text-muted">No rate limits: callers are limited only by the providers behind the endpoint.</p> : null}
      {rows.length > 0 ? (
        <div aria-hidden className="hidden gap-2 text-xs font-medium text-muted sm:grid sm:grid-cols-[9.5rem_minmax(0,1fr)_7rem_7rem_1.75rem]">
          <span>Applies to</span>
          <span>Principal</span>
          <span>Calls / min</span>
          <span>Tokens / min</span>
          <span />
        </div>
      ) : null}
      <ul aria-label="Rate limits" className="flex flex-col gap-2">
        {rows.map((row, i) => {
          const n = i + 1;
          const e = errors[row.id] ?? {};
          const messages = [e.principal, e.calls && `Calls: ${e.calls}`, e.tokens && `Tokens: ${e.tokens}`, e.row].filter(Boolean);
          return (
            <li key={row.id} aria-label={`Limit ${n}`} className="flex flex-col gap-1 border-b border-border pb-2 last:border-b-0 sm:border-b-0 sm:pb-0">
              <div className="grid grid-cols-2 items-center gap-2 sm:grid-cols-[9.5rem_minmax(0,1fr)_7rem_7rem_1.75rem]">
                <Select
                  aria-label={`Limit ${n} applies to`}
                  className="col-span-2 sm:col-span-1"
                  disabled={disabled}
                  value={row.key}
                  onValueChange={(key) => patch(row.id, { key: key as LimitKey, ...(needsPrincipal(key as LimitKey) ? {} : { principal: "" }) })}
                  options={LIMIT_KEYS.map((k) => ({ value: k, label: LIMIT_LABEL[k] }))}
                />
                {needsPrincipal(row.key) ? (
                  <Input
                    aria-label={`Limit ${n} ${LIMIT_LABEL[row.key].toLowerCase()}`}
                    className="col-span-2 sm:col-span-1"
                    disabled={disabled}
                    value={row.principal}
                    placeholder={PRINCIPAL_PLACEHOLDER[row.key]}
                    aria-invalid={e.principal ? true : undefined}
                    onChange={(event) => patch(row.id, { principal: event.target.value })}
                  />
                ) : (
                  <span className="col-span-2 text-xs text-muted sm:col-span-1">{LIMIT_HINT[row.key]}</span>
                )}
                <Input
                  aria-label={`Limit ${n} calls a minute`}
                  inputMode="numeric"
                  placeholder="No limit"
                  disabled={disabled}
                  value={row.calls}
                  aria-invalid={e.calls || e.row ? true : undefined}
                  onChange={(event) => patch(row.id, { calls: event.target.value })}
                />
                <Input
                  aria-label={`Limit ${n} tokens a minute`}
                  inputMode="numeric"
                  placeholder="No limit"
                  disabled={disabled}
                  value={row.tokens}
                  aria-invalid={e.tokens || e.row ? true : undefined}
                  onChange={(event) => patch(row.id, { tokens: event.target.value })}
                />
                <Button
                  variant="ghost"
                  size="sm"
                  icon={X}
                  iconOnly
                  aria-label={`Remove limit ${n}`}
                  disabled={disabled}
                  onClick={() => onChange(rows.filter((r) => r.id !== row.id))}
                />
              </div>
              {messages.length > 0 ? (
                <p role="alert" className="text-xs text-destructive">
                  {messages.join(" ")}
                </p>
              ) : null}
            </li>
          );
        })}
      </ul>
      <div>
        <Button size="sm" icon={Plus} disabled={disabled} onClick={add}>
          Add limit
        </Button>
      </div>
    </div>
  );
}
