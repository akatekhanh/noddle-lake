import { Plus, Trash2 } from "lucide-react";
import { Button, Input, Select } from "@/components/kit";
import type { AgentToolType } from "@/lib/api/endpoints/ai-agents";
import { MAX_TOOLS, newTool, TOOL_LABEL, TOOL_PLACEHOLDER, TOOL_RIGHT, TOOL_TYPES, type ToolDraft, type ToolErrors } from "./agent-form";

type Props = {
  tools: ToolDraft[];
  errors: Record<string, ToolErrors>;
  countError?: string;
  onChange: (tools: ToolDraft[]) => void;
};

/**
 * The tools of an agent: each a type, a reference and an optional
 * description that overrides the tool's own for the model. Rights on each
 * tool are the caller's, checked when the agent runs.
 */
export function ToolsEditor({ tools, errors, countError, onChange }: Props) {
  const patch = (key: string, change: Partial<ToolDraft>) => onChange(tools.map((t) => (t.key === key ? { ...t, ...change } : t)));
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 text-xs font-medium text-foreground">Tools</legend>
      {tools.length === 0 ? <p className="text-xs text-muted">No tools yet: the agent answers from the chat model alone.</p> : null}
      <ol aria-label="Tools" className="flex flex-col gap-2">
        {tools.map((tool, i) => {
          const err = errors[tool.key] ?? {};
          const n = i + 1;
          return (
            <li key={tool.key} className="flex flex-col gap-1.5 rounded-md border border-border p-2.5">
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-[9rem_minmax(0,1fr)_auto]">
                <Select
                  aria-label={`Tool ${n} type`}
                  value={tool.type}
                  onValueChange={(value) => patch(tool.key, { type: value as AgentToolType })}
                  options={TOOL_TYPES.map((t) => ({ value: t, label: TOOL_LABEL[t] }))}
                />
                <Input
                  aria-label={`Tool ${n} reference`}
                  className="font-mono"
                  placeholder={TOOL_PLACEHOLDER[tool.type]}
                  value={tool.ref}
                  aria-invalid={err.ref ? true : undefined}
                  onChange={(e) => patch(tool.key, { ref: e.target.value })}
                />
                <Button size="sm" variant="ghost" icon={Trash2} iconOnly aria-label={`Remove tool ${n}`} onClick={() => onChange(tools.filter((t) => t.key !== tool.key))} />
              </div>
              {err.ref ? (
                <p role="alert" className="text-xs text-destructive">
                  {err.ref}
                </p>
              ) : null}
              <Input
                aria-label={`Tool ${n} description`}
                placeholder="Description for the model (optional; else the tool's own)"
                value={tool.description}
                aria-invalid={err.description ? true : undefined}
                onChange={(e) => patch(tool.key, { description: e.target.value })}
              />
              {err.description ? (
                <p role="alert" className="text-xs text-destructive">
                  {err.description}
                </p>
              ) : null}
              <p className="text-[11px] text-muted">Callers of the agent need {TOOL_RIGHT[tool.type]}; a tool they may not run is not offered to the model.</p>
            </li>
          );
        })}
      </ol>
      <div className="flex items-center gap-2">
        <Button size="sm" icon={Plus} disabled={tools.length >= MAX_TOOLS} onClick={() => onChange([...tools, newTool()])}>
          Add tool
        </Button>
        <span className="text-xs text-muted tabular-nums">
          {tools.length} of {MAX_TOOLS}
        </span>
      </div>
      {countError ? (
        <p role="alert" className="text-xs text-destructive">
          {countError}
        </p>
      ) : null}
    </fieldset>
  );
}
