import type { AgentConfig, AgentTool, AgentToolType } from "@/lib/api/endpoints/ai-agents";

// The "New agent version" form as plain data (business-spec ai.agents,
// openapi AgentConfig): drafts, validation with the contract's limits, and
// the AgentConfig it sends. Tool references are checked for shape only; the
// gateway checks the caller's rights on each tool when the agent runs.

export const TOOL_TYPES: AgentToolType[] = ["uc_function", "vector_search", "mcp", "qa_space"];

export const TOOL_LABEL: Record<AgentToolType, string> = {
  uc_function: "Function",
  vector_search: "Vector index",
  mcp: "MCP server",
  qa_space: "Q&A space",
};

export const TOOL_PLACEHOLDER: Record<AgentToolType, string> = {
  uc_function: "catalog.schema.function",
  vector_search: "catalog.schema.index",
  mcp: "functions/<catalog>/<schema>",
  qa_space: "Q&A space id",
};

/** What the caller of the agent needs on a tool of this type (shown under the tools). */
export const TOOL_RIGHT: Record<AgentToolType, string> = {
  uc_function: "EXECUTE on the function",
  vector_search: "SELECT on the index",
  mcp: "the MCP server's own checks on each of its tools",
  qa_space: "CAN_RUN on the space",
};

export const MAX_TOOLS = 32;
export const MAX_PROMPT = 32_768;
export const MAX_REF = 512;
export const MAX_TOOL_DESCRIPTION = 2000;
export const DEFAULT_MAX_STEPS = 8;

export type ToolDraft = { key: string; type: AgentToolType; ref: string; description: string };

export type AgentDraft = {
  systemPrompt: string;
  chatEndpoint: string;
  tools: ToolDraft[];
  maxSteps: string;
  /** Empty: the chat endpoint's default. */
  temperature: string;
  /** Empty: the caller's first usable warehouse. */
  warehouseId: string;
  comment: string;
};

export type ToolErrors = { ref?: string; description?: string };

export type AgentErrors = {
  systemPrompt?: string;
  chatEndpoint?: string;
  tools: Record<string, ToolErrors>;
  toolCount?: string;
  maxSteps?: string;
  temperature?: string;
};

let nextKey = 0;

export function newTool(type: AgentToolType = "uc_function"): ToolDraft {
  return { key: `tool-${nextKey++}`, type, ref: "", description: "" };
}

/** A draft from an existing definition (to start the next version from it), or an empty one. */
export function agentDraft(from?: AgentConfig | null): AgentDraft {
  return {
    systemPrompt: from?.system_prompt ?? "",
    chatEndpoint: from?.chat_endpoint ?? "",
    tools: (from?.tools ?? []).map((t) => ({ ...newTool(t.type), ref: t.ref, description: t.description ?? "" })),
    maxSteps: String(from?.max_steps ?? DEFAULT_MAX_STEPS),
    temperature: from?.temperature === null || from?.temperature === undefined ? "" : String(from.temperature),
    warehouseId: from?.warehouse_id ?? "",
    comment: "",
  };
}

const THREE_PART = /^[^.\s]+\.[^.\s]+\.[^.\s]+$/;
const MCP_REF = /^(functions\/[^/\s]+\/[^/\s]+|vector-search\/[^/\s]+\/[^/\s]+|sql|qa-spaces\/[^/\s]+)$/;

/** The shape error of a tool reference, or undefined when it looks right. */
export function refError(type: AgentToolType, ref: string): string | undefined {
  const value = ref.trim();
  if (value === "") return "Enter the tool's reference.";
  if (value.length > MAX_REF) return `At most ${MAX_REF} characters.`;
  if ((type === "uc_function" || type === "vector_search") && !THREE_PART.test(value)) return `A full name: ${TOOL_PLACEHOLDER[type]}.`;
  if (type === "mcp" && !MCP_REF.test(value)) return "One of functions/<catalog>/<schema>, vector-search/<catalog>/<schema>, sql or qa-spaces/<id>.";
  if (type === "qa_space" && /\s/.test(value)) return "A Q&A space id has no spaces.";
  return undefined;
}

export function validateAgent(draft: AgentDraft): AgentErrors {
  const errors: AgentErrors = { tools: {} };
  if (draft.systemPrompt.length > MAX_PROMPT) errors.systemPrompt = `At most ${MAX_PROMPT} characters.`;
  if (draft.chatEndpoint.trim() === "") errors.chatEndpoint = "Pick the chat endpoint the agent thinks with.";
  if (draft.tools.length > MAX_TOOLS) errors.toolCount = `At most ${MAX_TOOLS} tools.`;
  const seen = new Set<string>();
  for (const tool of draft.tools) {
    const toolErrors: ToolErrors = {};
    const ref = refError(tool.type, tool.ref);
    const id = `${tool.type}:${tool.ref.trim()}`;
    if (ref) toolErrors.ref = ref;
    else if (seen.has(id)) toolErrors.ref = "This tool is listed already.";
    seen.add(id);
    if (tool.description.length > MAX_TOOL_DESCRIPTION) toolErrors.description = `At most ${MAX_TOOL_DESCRIPTION} characters.`;
    if (toolErrors.ref || toolErrors.description) errors.tools[tool.key] = toolErrors;
  }
  const steps = draft.maxSteps.trim();
  if (!/^\d+$/.test(steps) || Number(steps) < 1 || Number(steps) > 20) errors.maxSteps = "A whole number from 1 to 20.";
  const temperature = draft.temperature.trim();
  if (temperature !== "") {
    const t = Number(temperature);
    if (!Number.isFinite(t) || t < 0 || t > 2) errors.temperature = "From 0 to 2, or empty for the endpoint's default.";
  }
  return errors;
}

export function hasAgentErrors(errors: AgentErrors): boolean {
  return Boolean(errors.systemPrompt || errors.chatEndpoint || errors.toolCount || errors.maxSteps || errors.temperature || Object.keys(errors.tools).length > 0);
}

/** The AgentConfig of a valid draft. */
export function toAgentConfig(draft: AgentDraft): AgentConfig {
  const tools: AgentTool[] = draft.tools.map((t) => ({ type: t.type, ref: t.ref.trim(), description: t.description.trim() || null }));
  const config: AgentConfig = {
    chat_endpoint: draft.chatEndpoint.trim(),
    system_prompt: draft.systemPrompt,
    tools,
    max_steps: Number(draft.maxSteps.trim()),
    temperature: draft.temperature.trim() === "" ? null : Number(draft.temperature.trim()),
    warehouse_id: draft.warehouseId || null,
  };
  return config;
}
