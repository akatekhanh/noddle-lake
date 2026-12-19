"use client";

import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { AlertTriangle, Check } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { Button } from "@/components/kit";
import { validateMetricView, type MetricViewProblem, type MetricViewValidation } from "@/lib/api/endpoints/metric-views";
import type { YamlProblem } from "./yaml/create-yaml-editor";
import { lineOfPath } from "./yaml-path";

// Live validation of a definition being edited: validateMetricView on the
// text once typing pauses (it saves nothing and reads no catalog object), its
// problems listed with their YAML path under the editor and marked on their
// lines in it.

export const VALIDATE_DELAY_MS = 400;

function useDebounced<T>(value: T, delay: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), delay);
    return () => clearTimeout(timer);
  }, [value, delay]);
  return settled;
}

export type DefinitionCheck = {
  validation: MetricViewValidation | undefined;
  /** The text changed since the last answer, or a check is running. */
  checking: boolean;
  error: unknown;
  /** Problems with the editor line each is at (null: the document, or not found). */
  problems: (MetricViewProblem & { line: number | null })[];
};

export function useDefinitionCheck(text: string, enabled = true): DefinitionCheck {
  const settled = useDebounced(text, VALIDATE_DELAY_MS);
  const query = useQuery({
    queryKey: ["metric-view", "validate", settled],
    queryFn: () => validateMetricView(settled),
    enabled: enabled && settled.trim() !== "",
    staleTime: Infinity,
    placeholderData: keepPreviousData,
  });
  const validation = query.data;
  const problems = useMemo(() => (validation?.errors ?? []).map((p) => ({ ...p, line: lineOfPath(settled, p.path) })), [validation, settled]);
  return { validation, checking: enabled && (settled !== text || query.isFetching), error: query.error, problems };
}

/** Editor markers of a check. */
export function editorProblems(problems: DefinitionCheck["problems"]): YamlProblem[] {
  return problems.map((p) => ({ line: p.line, message: p.path ? `${p.path}: ${p.message}` : p.message }));
}

type Props = { check: DefinitionCheck; empty: boolean; onReveal?: (line: number) => void; id?: string };

/** The check's outcome under the editor: checking, valid with a summary, or each problem with its path. */
export function ValidationSummary({ check, empty, onReveal, id }: Props) {
  const { validation, checking, error, problems } = check;
  let body;
  if (empty) body = <p className="text-xs text-muted">Write a definition to check it.</p>;
  else if (error && !validation) body = <p className="text-xs text-muted">Could not check the definition right now; saving still validates it.</p>;
  else if (!validation) body = <p className="text-xs text-muted">Checking...</p>;
  else if (validation.valid) {
    const spec = validation.spec;
    const counts = spec ? `${spec.dimensions.length} ${spec.dimensions.length === 1 ? "dimension" : "dimensions"}, ${spec.measures.length} ${spec.measures.length === 1 ? "measure" : "measures"}` : "";
    body = (
      <p className="flex flex-wrap items-center gap-1.5 text-xs text-foreground">
        <Check aria-hidden className="size-3.5 text-muted" />
        <span>Valid{counts ? ` - ${counts}` : ""}.</span>
        {validation.sources.length > 0 ? <span className="text-muted">Reads {validation.sources.join(", ")}.</span> : null}
      </p>
    );
  } else {
    body = (
      <div className="flex flex-col gap-1">
        <p className="flex items-center gap-1.5 text-xs font-medium text-ink">
          <AlertTriangle aria-hidden className="size-3.5 text-destructive" />
          {problems.length === 1 ? "1 problem" : `${problems.length} problems`}
        </p>
        <ul aria-label="Definition problems" className="flex flex-col gap-0.5">
          {problems.map((p, i) => (
            <li key={`${p.path}:${i}`} className="flex flex-wrap items-baseline gap-x-2 text-xs">
              {p.line !== null && onReveal ? (
                <Button size="xs" variant="ghost" className="font-mono" onClick={() => onReveal(p.line!)} aria-label={`Go to ${p.path || "document"}, line ${p.line + 1}`}>
                  {p.path || "document"}
                </Button>
              ) : (
                <code className="font-mono text-ink">{p.path || "document"}</code>
              )}
              <span className="text-foreground">{p.message}</span>
            </li>
          ))}
        </ul>
      </div>
    );
  }
  return (
    <div id={id} aria-live="polite" className="flex min-h-5 flex-col gap-1">
      {body}
      {checking && validation && !empty ? <p className="sr-only">Checking...</p> : null}
    </div>
  );
}
