import { Chip } from "@/components/kit";
import { KeyValueList } from "@/components/patterns";
import type { AgentConfig } from "@/lib/api/endpoints/ai-agents";
import { DEFAULT_MAX_STEPS, TOOL_LABEL } from "./agent-form";

/**
 * An agent version's definition (M1): chat endpoint, step limit,
 * temperature, warehouse, the system prompt and the tools.
 */
export function AgentDefinition({ agent, label = "Agent definition" }: { agent: AgentConfig; label?: string }) {
  const tools = agent.tools ?? [];
  return (
    <section aria-label={label} className="flex flex-col gap-3">
      <KeyValueList
        items={[
          { label: "Chat endpoint", value: agent.chat_endpoint, mono: true },
          { label: "Max steps", value: String(agent.max_steps ?? DEFAULT_MAX_STEPS) },
          { label: "Temperature", value: agent.temperature === null || agent.temperature === undefined ? "Endpoint default" : String(agent.temperature) },
          { label: "Warehouse", value: agent.warehouse_id ?? "The caller's first usable warehouse", mono: Boolean(agent.warehouse_id) },
        ]}
      />
      <div className="flex flex-col gap-1">
        <h4 className="text-xs font-medium text-foreground">System prompt</h4>
        {agent.system_prompt ? (
          <pre className="max-h-56 overflow-auto rounded-md bg-subtle p-2 text-xs leading-5 whitespace-pre-wrap text-foreground">{agent.system_prompt}</pre>
        ) : (
          <p className="text-xs text-muted">None.</p>
        )}
      </div>
      <div className="flex flex-col gap-1">
        <h4 className="text-xs font-medium text-foreground">Tools ({tools.length})</h4>
        {tools.length === 0 ? (
          <p className="text-xs text-muted">No tools: the agent answers from the chat model alone.</p>
        ) : (
          <ul aria-label="Agent tools" className="flex flex-col divide-y divide-border rounded-md border border-border">
            {tools.map((tool) => (
              <li key={`${tool.type}:${tool.ref}`} className="flex flex-col gap-0.5 px-2.5 py-1.5">
                <span className="flex flex-wrap items-center gap-1.5">
                  <Chip size="sm" tone="outline">
                    {TOOL_LABEL[tool.type]}
                  </Chip>
                  <span className="font-mono text-xs break-all text-ink">{tool.ref}</span>
                </span>
                {tool.description ? <span className="text-xs text-muted">{tool.description}</span> : null}
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}
