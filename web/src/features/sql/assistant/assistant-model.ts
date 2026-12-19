import type { ServingEndpoint } from "@/lib/api/endpoints/ai";
import type { AssistantMode } from "./assistant-client";

// Pure helpers of the SQL assistant panel: slash commands, the pieces of
// an answer (text and SQL blocks, while it streams too), the line diff of
// a proposed replacement, and why the assistant is disabled.

export type SlashCommand = { name: "fix" | "explain" | "optimize" | "generate"; hint: string };

export const SLASH_COMMANDS: SlashCommand[] = [
  { name: "fix", hint: "Fix the statement from its last error" },
  { name: "explain", hint: "Explain the selection or the editor's SQL" },
  { name: "optimize", hint: "Make the SQL faster or simpler, same result" },
  { name: "generate", hint: "Write SQL for a request: /generate top 10 customers" },
];

/** What the composer's text asks for: a slash command and its words, else a chat question. */
export function parseInput(text: string): { mode: AssistantMode; rest: string } {
  const trimmed = text.trim();
  const match = /^\/(fix|explain|optimize|generate)\b\s*([\s\S]*)$/i.exec(trimmed);
  if (!match) return { mode: "chat", rest: trimmed };
  return { mode: match[1]!.toLowerCase() as AssistantMode, rest: match[2]!.trim() };
}

/** Slash commands matching a composer text that starts with "/" and has no space yet. */
export function slashSuggestions(text: string): SlashCommand[] {
  if (!/^\/\w*$/.test(text)) return [];
  const typed = text.slice(1).toLowerCase();
  return SLASH_COMMANDS.filter((c) => c.name.startsWith(typed));
}

export type Segment = { kind: "text"; text: string } | { kind: "sql"; text: string; closed: boolean };

/**
 * An answer as text and code blocks. An unclosed block (still streaming)
 * is a block too; a block in another language is kept as text.
 */
export function segments(answer: string): Segment[] {
  const out: Segment[] = [];
  const fence = /```([\w-]*)[^\n]*\n?/g;
  let at = 0;
  for (;;) {
    fence.lastIndex = at;
    const open = fence.exec(answer);
    if (!open) break;
    const lang = open[1]!.toLowerCase();
    const bodyStart = open.index + open[0].length;
    const close = answer.indexOf("```", bodyStart);
    const end = close < 0 ? answer.length : close;
    const before = answer.slice(at, open.index);
    if (before.trim()) out.push({ kind: "text", text: before.trim() });
    const body = answer.slice(bodyStart, end).replace(/\n$/, "");
    if (lang === "" || lang === "sql") out.push({ kind: "sql", text: body, closed: close >= 0 });
    else out.push({ kind: "text", text: answer.slice(open.index, close < 0 ? end : close + 3) });
    at = close < 0 ? answer.length : close + 3;
  }
  const tail = answer.slice(at);
  if (tail.trim()) out.push({ kind: "text", text: tail.trim() });
  return out;
}

export type DiffLine = { kind: "same" | "removed" | "added"; text: string };

/** A line diff (longest common subsequence) from `before` to `after`. */
export function lineDiff(before: string, after: string): DiffLine[] {
  const a = before.split("\n");
  const b = after.split("\n");
  const lcs: number[][] = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      lcs[i]![j] = a[i] === b[j] ? lcs[i + 1]![j + 1]! + 1 : Math.max(lcs[i + 1]![j]!, lcs[i]![j + 1]!);
    }
  }
  const out: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      out.push({ kind: "same", text: a[i]! });
      i++;
      j++;
    } else if (j < b.length && (i >= a.length || lcs[i]![j + 1]! >= lcs[i + 1]![j]!)) {
      out.push({ kind: "added", text: b[j]! });
      j++;
    } else {
      out.push({ kind: "removed", text: a[i]! });
      i++;
    }
  }
  return out;
}

const QUERY_LEVELS = new Set(["CAN_QUERY", "CAN_MANAGE"]);

/**
 * Why the assistant cannot be used here, or null when it can: the AI
 * platform must be on, the workspace must have a chat default endpoint
 * (Settings > AI functions) and the caller must hold CAN_QUERY on it.
 */
export function assistantBlock(opts: { aiEnabled: boolean; chatEndpoint: string | null | undefined; endpoints: readonly ServingEndpoint[] | undefined }): string | null {
  if (!opts.aiEnabled) return "The SQL assistant needs the AI platform in this workspace.";
  if (!opts.chatEndpoint) return "This workspace has no chat default endpoint. A workspace admin sets one in Settings > AI functions.";
  const endpoint = opts.endpoints?.find((e) => e.name === opts.chatEndpoint);
  if (!endpoint || !QUERY_LEVELS.has(endpoint.caller_level ?? "")) {
    return `Needs CAN_QUERY on the serving endpoint ${opts.chatEndpoint}. Ask its owner or a workspace admin for access.`;
  }
  return null;
}
